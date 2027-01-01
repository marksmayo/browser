//! Flex layout (CSS Flexible Box Layout 1, 9): sizing items along a line and across it, and
//! putting them where they ask to be.
//!
//! Items are placed along the flow: from the start of the main axis and of the cross axis,
//! wherever those are. Only at the end is that turned into left and top.

use super::*;

/// What laying out a box tells of it, when what comes of it is not kept: the height of its
/// content, and its first and last baseline counted from its top border edge.
#[derive(Clone, Copy, Default)]
pub(super) struct Measured {
    pub(super) h: f32,
    pub(super) first: Option<f32>,
    pub(super) last: Option<f32>,
}

/// What a measurement depends on: the box, its width, that of its container, the height that
/// shares are taken of, whether the box's own height counts, and the tracks a subgrid has.
pub(super) type MeasureKey = (u32, u32, u32, u32, bool, u64);

/// Where an absolutely positioned box stands if it does not say: as if it were the only item of
/// its container. The point it is held to is its static position.
#[derive(Clone, Copy, Default)]
pub struct Anchor {
    /// How much of the box is left of that point and above it: 0, a half or all of it.
    pub part: [f32; 2],
    /// The room it has, where it is not to stick out at the start.
    pub room: [Option<f32>; 2],
}

/// An item on its way through the algorithm. Sizes are of the content box.
#[derive(Clone)]
struct It {
    i: usize,
    /// Top, right, bottom, left; automatic ones are nothing until there is room to share.
    m: [f32; 4],
    auto: [bool; 4],
    /// Borders and paddings, across and down.
    edge: [f32; 2],
    base: f32,
    main: f32,
    min: f32,
    max: f32,
    grow: f32,
    shrink: f32,
    frozen: bool,
    /// The least size is still to be found: it matters only to an item that has to shrink.
    lazy: bool,
    /// The flex base size came from a length, or a share of one that is known.
    definite: bool,
    align: Align,
    safe: bool,
    stretch: bool,
    w: f32,
    h: f32,
    seen: Measured,
    /// The box itself is laid out, not only a copy of it, with this size.
    laid: Option<(f32, f32)>,
    gone: bool,
}

impl It {
    fn margins(&self, down: bool) -> f32 {
        if down { self.m[0] + self.m[2] } else { self.m[1] + self.m[3] }
    }
    /// What goes around the content along an axis.
    fn around(&self, down: bool) -> f32 {
        self.margins(down) + self.edge[usize::from(down)]
    }
    fn autos(&self, down: bool) -> (bool, bool) {
        if down { (self.auto[0], self.auto[2]) } else { (self.auto[3], self.auto[1]) }
    }
}

/// Room before the first of some things and between two of them, as an alignment shares out what
/// is `free`. `turned`: they run against the direction of writing.
pub(super) fn distribute(how: Justify, safe: bool, free: f32, n: usize, turned: bool, left: f32) -> (f32, f32) {
    let start = if turned { free } else { 0.0 };
    let many = n as f32;
    if free < 0.0 && (safe || matches!(how, Justify::Around | Justify::Evenly)) {
        return (start, 0.0);
    }
    match how {
        Justify::FlexEnd => (free, 0.0),
        Justify::Center => (free / 2.0, 0.0),
        Justify::Start | Justify::Baseline => (start, 0.0),
        Justify::End | Justify::LastBaseline => (free - start, 0.0),
        Justify::Left => (left, 0.0),
        Justify::Right => (free - left, 0.0),
        Justify::Between if n > 1 && free > 0.0 => (0.0, free / (many - 1.0)),
        Justify::Around if n > 0 => (free / many / 2.0, free / many),
        Justify::Evenly => (free / (many + 1.0), free / (many + 1.0)),
        _ => (0.0, 0.0),
    }
}

/// Flexbox 1, 9.7: share out the room of a line, freezing items as they meet a limit.
fn resolve(line: &mut [It], room: f32, gaps: f32, down: bool) {
    let around: f32 = line.iter().map(|it| it.around(down)).sum::<f32>() + gaps;
    let growing = around + line.iter().map(|it| it.main).sum::<f32>() < room;
    for it in line.iter_mut() {
        let factor = if growing { it.grow } else { it.shrink };
        it.frozen = factor == 0.0 || (growing && it.base > it.main) || (!growing && it.base < it.main);
    }
    let free = |line: &[It]| room - around - line.iter().map(|it| if it.frozen { it.main } else { it.base }).sum::<f32>();
    let whole = free(line);
    for _ in 0..=line.len() {
        if line.iter().all(|it| it.frozen) {
            break;
        }
        let mut left = free(line);
        let factors: f32 = line.iter().filter(|it| !it.frozen).map(|it| if growing { it.grow } else { it.shrink }).sum();
        // Factors that come to less than one take only that much of the room.
        if factors < 1.0 && (whole * factors).abs() < left.abs() {
            left = whole * factors;
        }
        let weights: f32 = line.iter().filter(|it| !it.frozen).map(|it| if growing { it.grow } else { it.shrink * it.base }).sum();
        let mut over = 0.0;
        for it in line.iter_mut().filter(|it| !it.frozen) {
            let weight = if growing { it.grow } else { it.shrink * it.base };
            let target = it.base + if weights > 0.0 { left * weight / weights } else { 0.0 };
            it.main = target.clamp(it.min, it.max).max(0.0);
            over += it.main - target;
        }
        for it in line.iter_mut().filter(|it| !it.frozen) {
            let weight = if growing { it.grow } else { it.shrink * it.base };
            let target = it.base + if weights > 0.0 { left * weight / weights } else { 0.0 };
            let off = it.main - target;
            it.frozen = over.abs() < 1e-3 || (over > 0.0 && off > 0.0) || (over < 0.0 && off < 0.0);
        }
    }
}

/// The baseline an item shares with others of its line, counted from its top margin edge, and
/// whether that is its first one (0) or its last (1). Only the items of a row stand side by side.
fn level(it: &It, row: bool) -> Option<(usize, f32)> {
    let (k, line) = match it.align {
        Align::Baseline => (0, it.seen.first),
        Align::LastBaseline => (1, it.seen.last),
        _ => return None,
    };
    (row && !it.auto[0] && !it.auto[2] && !it.gone).then(|| (k, it.m[0] + line.unwrap_or(it.h + it.edge[1])))
}

/// The first and last baseline of a box that has been laid out, where it has any.
pub(super) fn baselines(b: &LBox) -> (Option<f32>, Option<f32>) {
    let (first, last) = lines_of(b);
    if b.style.overflow == Overflow::Visible {
        return (first, last);
    }
    // Box Alignment 3, 9.1: what is scrolled away does not count.
    let bb = b.border_box();
    let hold = |line: Option<f32>| line.map(|l| l.max(bb.1).min(bb.3.max(bb.1)));
    (hold(first), hold(last))
}

fn lines_of(b: &LBox) -> (Option<f32>, Option<f32>) {
    if b.is_flex() || b.is_grid() {
        return (b.baseline, b.last_baseline.or(b.baseline));
    }
    if b.is_replaced() {
        return (None, None);
    }
    if b.is_table() {
        return (b.baseline, b.baseline);
    }
    fn first(b: &LBox) -> Option<f32> {
        if b.is_flex() || b.is_grid() || b.is_table() {
            return b.baseline;
        }
        if let Some(l) = b.lines.first() {
            return Some(l.baseline);
        }
        b.children.iter().filter(|c| !c.out_of_flow()).find_map(first)
    }
    (first(b), b.baseline)
}

impl Lay<'_> {
    /// Width over height of a box that keeps its shape, and whether that is of its border box.
    pub(super) fn ratio(&self, b: &LBox) -> Option<(f32, bool)> {
        let st = &b.style;
        let own = (st.aspect_ratio.abs(), st.border_box);
        if st.aspect_ratio > 0.0 {
            return Some(own);
        }
        let keeps = match &b.kind {
            Kind::Replaced(Replaced::Image(Some(i))) => !i.shapeless,
            Kind::Replaced(Replaced::Canvas(..)) => true,
            _ => false,
        };
        if keeps {
            let (w, h) = self.replaced_size(b);
            if w > 0.0 && h > 0.0 {
                return Some((w / h, false));
            }
        }
        // "auto 2 / 1": for a box that has no shape of its own.
        (st.aspect_ratio < 0.0).then_some(own)
    }

    /// Clamp a content width to `min-width` and `max-width`, whatever they are.
    pub(super) fn limit_w(&mut self, b: &LBox, w: f32, cb_w: f32) -> f32 {
        let st = b.style.clone();
        let mut w = w;
        if st.max_width.by_content() || st.min_width.by_content() {
            if let Some(m) = self.by_content(b, st.max_width, cb_w) {
                w = w.min(m);
            }
            w = self.clamp_w(&st, w, cb_w);
            if let Some(m) = self.by_content(b, st.min_width, cb_w) {
                w = w.max(m);
            }
            return w;
        }
        self.clamp_w(&st, w, cb_w)
    }

    /// The content width that `min-content`, `max-content` or `fit-content` stands for.
    pub(super) fn by_content(&mut self, b: &LBox, size: Size, cb_w: f32) -> Option<f32> {
        if !size.by_content() {
            return None;
        }
        let tall = self.tall.or_else(|| self.known_height(b, cb_w, None));
        let (mn, mx) = self.widths_at(b, tall);
        let st = &b.style;
        Some(match size {
            Size::Min => mn,
            Size::Fit => mx.min((cb_w - self.px_hextra(st, cb_w) - st.margin[1].or0(cb_w) - st.margin[3].or0(cb_w)).max(mn)),
            _ => mx,
        })
    }

    /// The limits that `min-height` and `max-height` set for the content box.
    pub(super) fn limits_h(&self, st: &Style, cb_w: f32, cb_h: Option<f32>) -> (f32, f32) {
        let adj = if st.border_box { self.px_vextra(st, cb_w) } else { 0.0 };
        let of = |s: Size| s.known(cb_h).map(|v| (v - adj).max(0.0));
        let min = of(st.min_height).unwrap_or(0.0);
        (min, of(st.max_height).unwrap_or(f32::INFINITY).max(min))
    }

    /// Lay out a copy of a box to learn its height. What was learnt is kept, so that boxes inside
    /// one another are not laid out twice as often at every level.
    pub(super) fn measure(&mut self, c: &LBox, cw: f32, cb_h: Option<f32>, w: f32, natural: bool) -> Measured {
        let s = &c.style;
        let shares = [s.height, s.min_height, s.max_height].iter().any(|s| matches!(s, Size::Pct(_) | Size::Calc(..)));
        let of = if shares { cb_h.map_or(u32::MAX, f32::to_bits) } else { u32::MAX };
        let key = (c.id, w.to_bits(), cw.to_bits(), of, natural, self.lease_mark(c, true));
        if let Some(m) = self.measured.get(&key) {
            return *m;
        }
        let mut copy = c.clone();
        (copy.forced_h, copy.loose, copy.natural) = (None, false, natural);
        let was = std::mem::replace(&mut self.measuring, true);
        self.layout_block(&mut copy, 0.0, cw, cb_h, 0.0, &mut Floats::new(), Some(w));
        self.measuring = was;
        let (first, last) = baselines(&copy);
        let m = Measured { h: copy.h, first, last };
        self.measured.insert(key, m);
        m
    }

    /// Lay out an item for good, or give one that has been laid out its height.
    #[allow(clippy::too_many_arguments)]
    fn settle(&mut self, c: &mut LBox, it: &mut It, cw: f32, cb_h: Option<f32>, h: f32, loose: bool) {
        match it.laid {
            Some((w, was)) if w == it.w => {
                if c.middle && !c.is_flex() && !c.is_grid() {
                    centre(c, h - was);
                }
                (c.auto_h, c.follows) = (false, loose);
            }
            _ => {
                // A table that is as tall as it makes itself is left to it: its caption counts too.
                let own = c.is_table() && (h - self.measure(c, cw, cb_h, it.w, false).h).abs() < 0.01;
                (c.forced_h, c.loose) = (Some(h).filter(|_| !own), loose);
                self.layout_block(c, 0.0, cw, cb_h, 0.0, &mut Floats::new(), Some(it.w));
                (c.forced_h, c.loose) = (None, false);
            }
        }
        c.h = h;
        it.laid = Some((it.w, h));
        (it.seen.first, it.seen.last) = baselines(c);
    }

    /// Learn an item's height at its width: from a copy if its insides depend on its height, else
    /// by laying it out for good. With `natural` its own height and limits do not count.
    fn look(&mut self, c: &mut LBox, it: &mut It, cw: f32, cb_h: Option<f32>, natural: bool, copy: bool) {
        if copy || height_sensitive(c) {
            it.seen = self.measure(c, cw, cb_h, it.w, natural);
            return;
        }
        if let Some((w, h)) = it.laid {
            if w == it.w {
                it.seen.h = h;
                return;
            }
        }
        (c.forced_h, c.loose, c.natural) = (None, false, natural);
        self.layout_block(c, 0.0, cw, cb_h, 0.0, &mut Floats::new(), Some(it.w));
        c.natural = false;
        it.laid = Some((it.w, c.h));
        let (first, last) = baselines(c);
        it.seen = Measured { h: c.h, first, last };
    }

    /// The height that a replaced box gets from its width.
    pub(super) fn replaced_height(&self, b: &LBox, w: f32, cw: f32) -> f32 {
        let (w0, h0) = self.replaced_size(b);
        match self.ratio(b) {
            Some(r) => self.down(b, r, w, cw),
            None if matches!(&b.kind, Kind::Replaced(Replaced::Image(Some(i))) if i.shapeless) => h0,
            None if w0 > 0.0 && matches!(b.kind, Kind::Replaced(Replaced::Image(_) | Replaced::Empty)) => w * h0 / w0,
            None => h0,
        }
    }

    /// The size of a replaced box left to itself, within its limits: `h` is its height if known.
    pub(super) fn natural_size(&mut self, c: &LBox, h: Option<f32>, cw: f32, cb_h: Option<f32>) -> (f32, f32) {
        let (w0, h0) = self.replaced_size(c);
        let (lo, hi) = self.limits_h(&c.style, cw, cb_h);
        match (self.ratio(c), h) {
            (Some(r), Some(h)) => (self.across(c, r, h, cw), h),
            (Some(r), None) => {
                let from = if c.style.aspect_ratio > 0.0 || h0 == 0.0 { self.down(c, r, w0, cw) } else { h0 };
                let h = from.clamp(lo, hi);
                (if h == from { w0 } else { self.across(c, r, h, cw) }, h)
            }
            (None, h) => (w0, h.unwrap_or(h0).clamp(lo, hi)),
        }
    }

    /// The content width that goes with a content height, for a box that keeps its shape.
    pub(super) fn across(&self, c: &LBox, (r, whole): (f32, bool), h: f32, cw: f32) -> f32 {
        if whole { ((h + self.px_vextra(&c.style, cw)) * r - self.px_hextra(&c.style, cw)).max(0.0) } else { h * r }
    }

    /// The content height that goes with a content width.
    pub(super) fn down(&self, c: &LBox, (r, whole): (f32, bool), w: f32, cw: f32) -> f32 {
        if whole { ((w + self.px_hextra(&c.style, cw)) / r - self.px_vextra(&c.style, cw)).max(0.0) } else { w / r }
    }

    /// The content height an item says it has, if that is known.
    fn own_height(&self, c: &LBox, it: &It, known_h: Option<f32>) -> Option<f32> {
        let s = &c.style;
        let given = if c.own_size.1 { None } else { s.height.known(known_h) };
        given.map(|h| (h - if s.border_box { it.edge[1] } else { 0.0 }).max(0.0))
    }

    /// 9.2 and 4.5 for an item of a row: the width it starts from, and its limits.
    fn width_base(&mut self, c: &LBox, it: &mut It, cw: f32, spec_h: Option<f32>, known_h: Option<f32>, multi: bool) {
        let s = c.style.clone();
        let adj = if s.border_box { it.edge[0] } else { 0.0 };
        let len = |v: Size| v.resolve(cw).map(|v| (v - adj).max(0.0));
        let own = if c.own_size.0 { Size::Auto } else { s.width };
        let basis = if s.flex_basis.is_auto() { own } else { s.flex_basis };
        let (lo, hi) = self.limits_h(&s, cw, known_h);
        let ratio = self.ratio(c);
        // Its height, where it is known before its width.
        let filled = spec_h.filter(|_| it.stretch && !multi).map(|h| (h - it.around(true)).max(0.0));
        let height = self.own_height(c, it, known_h).or(filled).map(|h| h.clamp(lo, hi));
        let clips = s.overflow != Overflow::Visible;
        let (least, most) = if c.is_replaced() {
            let w = self.natural_size(c, height, cw, known_h).0;
            // Sizing 3, 5.2.2: one as wide as a share of its container can be squeezed.
            let least = match own {
                Size::Pct(_) => 0.0,
                Size::Calc(v, _) => (v - adj).max(0.0),
                _ => w,
            };
            (least, w)
        } else if len(basis).is_some() && (clips || !s.min_width.is_auto()) && !s.min_width.by_content() && !s.max_width.by_content() && !c.is_table() {
            (0.0, 0.0)
        } else if c.is_table() && !s.flex_basis.is_auto() && !own.is_auto() {
            // What its cells need, not what it says.
            let mut bare = LBox { id: next_id(), ..c.clone() };
            Rc::make_mut(&mut bare.style).width = Size::Auto;
            self.widths_at(&bare, height)
        } else {
            self.widths_at(c, height)
        };
        let shaped = ratio.zip(height).filter(|_| !c.is_replaced()).map(|(r, h)| self.across(c, r, h, cw));
        let room = cw - it.around(false);
        let fit = |least: f32, most: f32| most.min(room.max(least));
        let by = |v: Size| match v {
            Size::Min => shaped.unwrap_or(least),
            Size::Fit => shaped.unwrap_or(fit(least, most)),
            _ => shaped.unwrap_or(most),
        };
        it.definite = len(basis).is_some();
        it.base = len(basis).unwrap_or_else(|| by(basis));
        it.max = len(s.max_width).unwrap_or(if s.max_width.by_content() { by(s.max_width) } else { f32::INFINITY });
        it.min = match s.min_width {
            v if c.is_table() => least.max(len(v).unwrap_or(0.0)),
            Size::Auto if clips && !c.own_size.0 => 0.0,
            // An <svg> gives way like anything else that has no content to protect.
            Size::Auto if matches!(&c.kind, Kind::Replaced(Replaced::Image(Some(img))) if img.inline_svg) => 0.0,
            Size::Auto => {
                let mut content = least;
                if let Some(r) = ratio.filter(|_| !c.is_replaced()) {
                    // The limits across hold along the row too, for a box that keeps its shape.
                    content = content.min(if hi.is_finite() { self.across(c, r, hi, cw) } else { f32::INFINITY }).max(if lo > 0.0 { self.across(c, r, lo, cw) } else { 0.0 });
                }
                len(own).map_or(content, |w| w.min(content)).min(it.max)
            }
            v => len(v).unwrap_or_else(|| by(v)),
        };
        it.max = it.max.max(it.min);
        it.main = it.base.clamp(it.min, it.max);
    }

    /// The same for an item of a column: its width first, then the height it starts from.
    #[allow(clippy::too_many_arguments)]
    fn height_base(&mut self, c: &mut LBox, it: &mut It, cw: f32, limit: Option<f32>, known_h: Option<f32>, multi: bool, copy: bool) {
        let s = c.style.clone();
        let own_w = if c.own_size.0 { Size::Auto } else { s.width };
        let ratio = self.ratio(c);
        let (lo, hi) = self.limits_h(&s, cw, known_h);
        let own_h = self.own_height(c, it, known_h);
        let room = (cw - it.around(false)).max(0.0);
        let w = if let Some(w) = own_w.resolve(cw) {
            (w - if s.border_box { it.edge[0] } else { 0.0 }).max(0.0)
        } else if let Some(w) = self.by_content(c, own_w, cw) {
            w
        } else if it.stretch && !multi {
            room
        } else if c.is_replaced() {
            self.natural_size(c, own_h.map(|h| h.clamp(lo, hi)), cw, known_h).0
        } else if let (Some(r), Some(h)) = (ratio, own_h) {
            self.across(c, r, h.clamp(lo, hi), cw)
        } else {
            let (mn, mx) = self.widths_at(c, own_h.map(|h| h.clamp(lo, hi)));
            mx.min(room.max(mn))
        };
        let w = if c.is_table() { w.max(self.intrinsic_content(c).0) } else { w };
        it.w = self.limit_w(c, w, cw);
        // Its width may still change, and laying it out uses it up.
        let copy = copy || multi;

        let adj = if s.border_box { it.edge[1] } else { 0.0 };
        let len = |v: Size| v.known(known_h).map(|v| (v - adj).max(0.0));
        // The height a table says it has is without its caption, and never less than its rows need.
        let basis = if s.flex_basis.is_auto() { own_h.filter(|_| !c.is_table()) } else { len(s.flex_basis) };
        // The height of its content, if it has one that nothing need be laid out for.
        let plain = if c.is_replaced() {
            // The limits of its height say nothing of where it starts from.
            let (w0, h0) = self.replaced_size(c);
            let free = own_w.is_auto() && !(it.stretch && !multi) && h0 > 0.0 && self.limit_w(c, w0, cw) == w0;
            Some(if free { h0 } else { self.replaced_height(c, it.w, cw) })
        } else if let (true, Size::Px(h)) = (c.own_size.1, s.height) {
            Some(h)
        } else {
            None
        };
        let shaped = plain.or_else(|| ratio.map(|r| self.down(c, r, it.w, cw)));
        it.definite = basis.is_some();
        it.base = match basis.or(shaped) {
            Some(h) => h,
            None => {
                self.look(c, it, cw, known_h, !c.is_table() || own_h.is_none(), copy);
                it.seen.h
            }
        };
        it.max = if s.max_height.by_content() {
            self.look(c, it, cw, known_h, true, copy);
            it.seen.h
        } else {
            len(s.max_height).unwrap_or(f32::INFINITY)
        };
        it.min = match s.min_height {
            v if c.is_table() => {
                self.look(c, it, cw, known_h, true, copy);
                it.seen.h.max(len(v).unwrap_or(0.0))
            }
            Size::Auto if s.overflow != Overflow::Visible && !c.own_size.1 => 0.0,
            Size::Auto if matches!(&c.kind, Kind::Replaced(Replaced::Image(Some(img))) if img.inline_svg) => 0.0,
            Size::Auto if plain.is_some() => plain.unwrap_or(0.0).min(own_h.unwrap_or(f32::INFINITY)).min(it.max),
            // It cannot be squeezed: what its content needs is not asked for.
            Size::Auto if s.flex_basis.is_auto() && own_h.is_some() => {
                it.lazy = limit.is_some() && it.shrink > 0.0;
                0.0
            }
            Size::Min | Size::Max | Size::Fit | Size::Auto | Size::Content => {
                self.look(c, it, cw, known_h, true, copy);
                let own = if s.min_height.is_auto() { own_h.unwrap_or(f32::INFINITY).min(it.max) } else { f32::INFINITY };
                it.seen.h.min(own)
            }
            v => len(v).unwrap_or(0.0),
        };
        it.max = it.max.max(it.min);
        it.main = it.base.clamp(it.min, it.max);
    }

    /// 9.4: how tall an item of a row is at the width it got. `line` is the height of the only line, if known.
    #[allow(clippy::too_many_arguments)]
    fn height_across(&mut self, c: &mut LBox, it: &mut It, cw: f32, line: Option<f32>, known_h: Option<f32>, copy: bool) {
        let (lo, hi) = self.limits_h(&c.style, cw, known_h);
        let own = self.own_height(c, it, known_h).filter(|_| !c.is_table());
        let filled = line.filter(|_| it.stretch).map(|h| (h - it.around(true)).max(0.0));
        let plain = if c.is_replaced() {
            Some(self.replaced_height(c, it.w, cw))
        } else if let (true, Size::Px(h)) = (c.own_size.1, c.style.height) {
            Some(h)
        } else {
            None
        };
        let known = own.or(filled).or(plain).map(|h| h.clamp(lo, hi)).filter(|_| !c.is_table());
        // An item that keeps the height it comes to by itself is laid out for good at once: no copy tells it another.
        let kept = known.is_none() && !copy && !self.measuring && it.laid.is_none() && !it.stretch && !c.is_table() && self.ratio(c).is_none();
        if kept && height_sensitive(c) {
            self.layout_block(c, 0.0, cw, known_h, 0.0, &mut Floats::new(), Some(it.w));
            it.laid = Some((it.w, c.h));
            let (first, last) = baselines(c);
            it.seen = Measured { h: c.h, first, last };
        } else if known.is_none() || (matches!(it.align, Align::Baseline | Align::LastBaseline) && !c.is_replaced()) {
            self.look(c, it, cw, known_h, false, copy);
        }
        // A table is never less tall than its rows need.
        it.h = known.unwrap_or(it.seen.h.max(filled.filter(|_| c.is_table()).unwrap_or(0.0)));
    }

    /// 9.9.1: the least and the greatest width of a row: such that every item, once the room is
    /// shared out, is as wide as it would be by itself.
    pub(super) fn row_widths(&mut self, b: &LBox) -> (f32, f32) {
        struct Part {
            base: [f32; 2],
            size: [f32; 2],
            grow: f32,
            shrink: f32,
            inner: f32,
            min: f32,
            max: f32,
        }
        let mut parts: Vec<Part> = Vec::new();
        for c in b.children.iter().filter(|c| !c.style.is_abs()) {
            let s = c.style.clone();
            // One that is stretched to a known height is as wide as that makes it.
            let filled = self.tall.filter(|_| {
                let align = if s.align_self == Align::Auto { b.style.align_items } else { s.align_self };
                !b.style.flex_wrap && s.height.is_auto() && matches!(align, Align::Normal | Align::Stretch) && !s.margin[0].is_auto() && !s.margin[2].is_auto()
            });
            let tall = match filled {
                Some(h) => {
                    let (lo, hi) = self.limits_h(&s, 0.0, self.tall);
                    Some((h - self.px_vextra(&s, 0.0) - s.margin[0].or0(0.0) - s.margin[2].or0(0.0)).max(0.0).clamp(lo, hi))
                }
                None => self.known_height(c, 0.0, self.tall),
            };
            let (least, most) = self.outer_widths(c, tall);
            let mut p = Part { base: [least, most], size: [least, most], grow: s.flex_grow, shrink: s.flex_shrink, inner: 1.0, min: least, max: most };
            // An item that starts from its own width comes to that.
            let own = if c.own_size.0 { Size::Auto } else { s.width };
            if !s.flex_basis.is_auto() && matches!(s.flex_basis, Size::Px(_) | Size::Min) {
                let edges = self.px_hextra(&s, 0.0);
                let around = edges + s.margin[1].or0(0.0) + s.margin[3].or0(0.0);
                let adj = if s.border_box { edges } else { 0.0 };
                let content = self.widths_at(c, tall);
                p.inner = match s.flex_basis {
                    Size::Px(v) => (v - adj).max(0.0),
                    _ => content.0,
                };
                p.base = [p.inner + around; 2];
                let limit = |v: Size| match v {
                    Size::Px(v) => Some((v - adj).max(0.0)),
                    Size::Min => Some(content.0),
                    Size::Max => Some(content.1),
                    _ => None,
                };
                p.max = around + limit(s.max_width).unwrap_or(f32::INFINITY);
                p.min = around + limit(s.min_width).unwrap_or_else(|| if s.overflow != Overflow::Visible && !c.own_size.0 { 0.0 } else { limit(own).unwrap_or(content.0).min(content.0) });
                p.max = p.max.max(p.min);
            } else {
                p.min = f32::NEG_INFINITY;
                p.max = f32::INFINITY;
            }
            parts.push(p);
        }
        let gap = b.style.gap.1.or0(0.0);
        let gaps = gap * (parts.len() as f32 - 1.0).max(0.0);
        let total = |k: usize| {
            // How far each item is from what it would be, in shares of the room; the largest counts.
            let share = |p: &Part| match p.size[k] - p.base[k] {
                d if d > 0.0 => if p.grow >= 1.0 { d / p.grow } else { d * p.grow },
                d if d < 0.0 => if p.shrink * p.inner > 0.0 { d / (p.shrink * p.inner) } else { f32::NEG_INFINITY },
                _ => 0.0,
            };
            let mut most = parts.iter().map(share).fold(f32::NEG_INFINITY, f32::max);
            let factors: f32 = parts.iter().map(|p| p.grow).sum();
            if most > 0.0 && factors < 1.0 {
                most /= factors;
            }
            // The widest that any run of items is: a negative margin at the end of a line takes nothing off.
            let (mut sum, mut widest) = (0.0f32, 0.0f32);
            for p in &parts {
                sum += if most > 0.0 {
                    (p.base[k] + p.grow * most).max(p.min).min(p.max)
                } else if p.size[k] <= p.base[k] && p.shrink > 0.0 {
                    p.size[k]
                } else {
                    p.base[k].max(p.min).min(p.max)
                };
                widest = widest.max(sum);
            }
            if b.style.flex_wrap { widest } else { sum.max(0.0) }
        };
        if b.style.flex_wrap {
            let least = parts.iter().map(|p| {
                let mut w = p.size[0];
                if p.grow == 0.0 {
                    w = w.min(p.base[0]);
                }
                if p.shrink == 0.0 {
                    w = w.max(p.base[0]);
                }
                w.max(p.min).min(p.max)
            });
            return (least.fold(0.0, f32::max), total(1) + gaps);
        }
        (total(0) + gaps, total(1) + gaps)
    }

    /// 9.9.2: how wide the columns are together that items make in a container `tall` pixels tall.
    pub(super) fn columns_width(&mut self, b: &LBox, tall: f32) -> (f32, f32) {
        let was = self.tall.take();
        let (gap, line_gap) = (b.style.gap.0.or0(tall), b.style.gap.1.or0(0.0));
        let mut order: Vec<&LBox> = b.children.iter().filter(|c| !c.style.is_abs()).collect();
        order.sort_by_key(|c| c.style.order);
        let (mut all, mut wide, mut used, mut any) = (0.0f32, 0.0f32, 0.0f32, false);
        for c in order {
            let s = c.style.clone();
            self.tall = Some(tall);
            let outer = self.intrinsic_outer(c).1;
            self.tall = None;
            let around = self.px_hextra(&s, 0.0) + s.margin[1].or0(0.0) + s.margin[3].or0(0.0);
            let edges = self.px_vextra(&s, 0.0);
            let (lo, hi) = self.limits_h(&s, 0.0, Some(tall));
            let basis = if s.flex_basis.is_auto() { s.height } else { s.flex_basis };
            let h = match basis.known(Some(tall)) {
                Some(h) => (h - if s.border_box { edges } else { 0.0 }).max(0.0),
                None => self.measure(c, outer, Some(tall), (outer - around).max(0.0), true).h,
            };
            let size = h.clamp(lo, hi) + edges + s.margin[0].or0(0.0) + s.margin[2].or0(0.0);
            if any && used + gap + size > tall + 0.01 {
                all += wide + line_gap;
                (wide, used, any) = (0.0, 0.0, false);
            }
            used += size + if any { gap } else { 0.0 };
            wide = wide.max(outer);
            any = true;
        }
        self.tall = was;
        (all + wide, all + wide)
    }

    /// Lay out the items of a flex container. Returns the height of its content.
    pub(super) fn layout_flex(&mut self, b: &mut LBox, spec_h: Option<f32>, cb_h: Option<f32>) -> f32 {
        let st = b.style.clone();
        let (cx, cy, cw) = (b.x, b.y, b.w);
        let row = matches!(st.flex_direction, FlexDir::Row | FlexDir::RowReverse);
        let down = !row;
        let backwards = matches!(st.flex_direction, FlexDir::RowReverse | FlexDir::ColumnReverse);
        // Along and across, the flow may run from the right for more reasons than one.
        let mirrored = backwards != (row && st.rtl);
        let turned = st.flex_wrap_reverse != (down && st.rtl);
        let multi = st.flex_wrap;
        // The height that shares of it are taken of.
        let known_h = spec_h.filter(|_| !b.loose);
        let (row_gap, col_gap) = (st.gap.0.or0(known_h.unwrap_or(0.0)), st.gap.1.or0(cw));
        let (gap, line_gap) = if row { (col_gap, row_gap) } else { (row_gap, col_gap) };
        let (min_h, max_h) = if b.forced_h.is_some() || b.natural { (0.0, f32::INFINITY) } else { self.limits_h(&st, b.w + b.hextra(), cb_h) };
        let mut children = std::mem::take(&mut b.children);

        // ── what each item brings (9.2) ──
        let mut items: Vec<It> = Vec::with_capacity(children.len());
        let mut order: Vec<usize> = (0..children.len()).filter(|&i| !children[i].style.is_abs()).collect();
        order.sort_by_key(|&i| children[i].style.order);
        let mut collapsed = false;
        for &i in &order {
            let s = children[i].style.clone();
            let (align, safety) = if s.align_self == Align::Auto { (st.align_items, st.safety[1]) } else { (s.align_self, s.safety[2]) };
            let auto = [0, 1, 2, 3].map(|k| s.margin[k].is_auto());
            let cross_auto = if row { auto[0] || auto[2] } else { auto[1] || auto[3] };
            let free = if row { s.height.is_auto() && !s.height_fit || children[i].own_size.1 } else { s.width.is_auto() || children[i].own_size.0 };
            collapsed |= s.visibility == Visibility::Collapse;
            items.push(It {
                i,
                m: [0, 1, 2, 3].map(|k| s.margin[k].or0(cw)),
                auto,
                edge: [self.px_hextra(&s, cw), self.px_vextra(&s, cw)],
                base: 0.0,
                main: 0.0,
                min: 0.0,
                max: f32::INFINITY,
                grow: s.flex_grow,
                shrink: s.flex_shrink,
                frozen: false,
                lazy: false,
                definite: false,
                align,
                safe: safety == 1,
                stretch: matches!(align, Align::Normal | Align::Stretch) && free && !cross_auto,
                w: 0.0,
                h: 0.0,
                seen: Measured::default(),
                laid: None,
                gone: false,
            });
        }
        for it in &mut items {
            let c = &mut children[it.i];
            if row { self.width_base(c, it, cw, spec_h, known_h, multi) } else { self.height_base(c, it, cw, spec_h.or(Some(max_h).filter(|h| h.is_finite())), known_h, multi, collapsed) }
        }
        let limit = if row { cw } else { spec_h.unwrap_or(max_h) };
        if items.iter().any(|it| it.lazy) {
            let used: f32 = items.iter().map(|it| it.main + it.around(down)).sum::<f32>() + gap * (items.len() as f32 - 1.0);
            for it in items.iter_mut().filter(|it| it.lazy && used > limit) {
                self.look(&mut children[it.i], it, cw, known_h, true, true);
                it.min = it.seen.h.min(it.base).min(it.max);
            }
        }

        // Where an item is collapsed, the lines are made twice: as if it were not, to learn how
        // much room its line keeps for it across, and without it (4.4).
        let mut struts: Vec<f32> = vec![0.0; items.len()];
        let whole = items.clone();
        let mut again = collapsed;
        let (lines, mut crosses, room, inner) = loop {
            // ── lines (9.3) ──
            let mut lines: Vec<std::ops::Range<usize>> = Vec::new();
            let (mut start, mut used) = (0, 0.0);
            for (k, it) in items.iter().enumerate() {
                let size = it.main + it.around(down);
                if multi && k > start && used + gap + size > limit + 0.01 {
                    lines.push(start..k);
                    (start, used) = (k, 0.0);
                }
                used += size + if k > start { gap } else { 0.0 };
            }
            if !items.is_empty() {
                lines.push(start..items.len());
            }
            let gaps = |line: &std::ops::Range<usize>| gap * (line.len() as f32 - 1.0).max(0.0);
            // The room along the main axis: given, or as much as the longest line takes.
            let room = if row {
                cw
            } else {
                spec_h.unwrap_or_else(|| {
                    let longest = lines.iter().map(|l| items[l.clone()].iter().map(|it| it.main + it.around(down)).sum::<f32>() + gaps(l)).fold(0.0, f32::max);
                    longest.clamp(min_h, max_h)
                })
            };

            // ── along the lines, then across them (9.3 and 9.4) ──
            let mut crosses: Vec<f32> = Vec::with_capacity(lines.len());
            for line in &lines {
                resolve(&mut items[line.clone()], room, gaps(line), down);
                let (mut most, mut above, mut below) = (0.0f32, [f32::NEG_INFINITY; 2], [f32::NEG_INFINITY; 2]);
                for it in &mut items[line.clone()] {
                    if it.gone {
                        continue;
                    }
                    let c = &mut children[it.i];
                    if row {
                        it.w = it.main;
                        self.height_across(c, it, cw, spec_h.filter(|_| !multi), known_h, again);
                    } else {
                        it.h = it.main;
                        // A box that keeps its shape is as wide as its height makes it.
                        if let (Some(r), true) = (self.ratio(c), (c.is_replaced() || c.children.is_empty()) && c.style.width.is_auto() && (multi || !it.stretch)) {
                            let w = self.across(c, r, it.h, cw);
                            it.w = self.limit_w(c, w, cw);
                        }
                    }
                    let outer = if row { it.h + it.around(true) } else { it.w + it.around(false) };
                    match level(it, row) {
                        Some((k, line)) => {
                            above[k] = above[k].max(line);
                            below[k] = below[k].max(outer - line);
                        }
                        None => most = most.max(outer),
                    }
                }
                for k in 0..2 {
                    most = most.max(above[k] + below[k]);
                }
                for k in line.clone() {
                    most = most.max(struts[k]);
                }
                crosses.push(most.max(0.0));
            }
            let across = if row { spec_h } else { Some(cw) };
            let inner = across.unwrap_or_else(|| (crosses.iter().sum::<f32>() + line_gap * (lines.len() as f32 - 1.0).max(0.0)).clamp(min_h, max_h));
            if !multi && !lines.is_empty() {
                crosses[0] = inner;
            }
            if !std::mem::take(&mut again) {
                break (lines, crosses, room, inner);
            }
            for (l, line) in lines.iter().enumerate() {
                for k in line.clone().filter(|&k| children[items[k].i].style.visibility == Visibility::Collapse) {
                    struts[k] = crosses[l];
                }
            }
            items = whole.clone();
            for it in items.iter_mut().filter(|it| children[it.i].style.visibility == Visibility::Collapse) {
                (it.gone, it.m, it.auto, it.edge, it.lazy) = (true, [0.0; 4], [false; 4], [0.0; 2], false);
                (it.base, it.main, it.min, it.max, it.w, it.h) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            }
        };

        // ── the lines share what is left across (9.4, 8.4) ──
        let (mut lead, mut apart) = (0.0, 0.0);
        if multi && !lines.is_empty() {
            let free = inner - crosses.iter().sum::<f32>() - line_gap * (lines.len() as f32 - 1.0);
            if matches!(st.align_content, Justify::Normal | Justify::Stretch) {
                if free > 0.0 {
                    let each = free / lines.len() as f32;
                    crosses.iter_mut().for_each(|c| *c += each);
                }
            } else {
                (lead, apart) = distribute(st.align_content, st.safety[0] == 1, free, lines.len(), st.flex_wrap_reverse, 0.0);
            }
        }

        // ── every item gets its size (9.4, 11) ──
        for (line, &cross) in lines.iter().zip(&crosses) {
            for it in &mut items[line.clone()] {
                let c = &mut children[it.i];
                if it.gone {
                    // It takes part in nothing but the height of its line.
                    c.children.clear();
                    c.lines.clear();
                    (c.w, c.h, c.p, c.b, c.m) = (0.0, 0.0, [0.0; 4], [0.0; 4], [0.0; 4]);
                    continue;
                }
                let loose;
                if row {
                    if it.stretch {
                        let (lo, hi) = self.limits_h(&c.style, cw, known_h);
                        it.h = (cross - it.around(true)).max(0.0).clamp(lo, hi).max(if c.is_table() { it.seen.h } else { 0.0 });
                    }
                    // 9.8: only a stretched item has a height that what is in it may take shares of.
                    loose = !it.stretch && self.own_height(c, it, known_h).is_none() && self.ratio(c).is_none();
                } else {
                    if it.stretch && multi {
                        it.w = self.limit_w(c, (cross - it.around(false)).max(0.0), cw);
                    } else if multi && c.style.width.is_auto() && !c.is_replaced() && !c.is_table() && c.style.aspect_ratio == 0.0 {
                        // It fits into its line, which may be wider than the container.
                        let (mn, mx) = self.widths_at(c, None);
                        it.w = self.limit_w(c, mx.min((cross - it.around(false)).max(mn)), cw);
                    }
                    loose = known_h.is_none() && !(it.definite && it.main == it.base);
                }
                if !self.measuring {
                    let h = it.h;
                    self.settle(c, it, cw, known_h, h, loose);
                } else if it.laid.is_none() && (it.seen.first.is_none() || down) {
                    let w = it.w;
                    it.seen = self.measure(c, cw, known_h, w, false);
                }
            }
        }

        // ── and its place (9.5, 9.6) ──
        let mut at = lead;
        // The first and last baseline of each item, on the page.
        let mut own_lines: Vec<(f32, f32)> = vec![(0.0, 0.0); items.len()];
        for (line, &cross) in lines.iter().zip(&crosses) {
            let list = &items[line.clone()];
            let gaps = gap * (line.len() as f32 - 1.0);
            let free = room - gaps - list.iter().map(|it| it.around(down) + if row { it.w } else { it.h }).sum::<f32>();
            let autos: usize = list.iter().map(|it| { let (a, z) = it.autos(down); usize::from(a) + usize::from(z) }).sum();
            let share = if autos > 0 && free > 0.0 { free / autos as f32 } else { 0.0 };
            // Left and right mean something along a row only; in a column they are its start.
            let left = if row && mirrored { free } else { 0.0 };
            let (mut pos, between) = match st.justify_content {
                _ if share > 0.0 => (0.0, 0.0),
                Justify::Left | Justify::Right if down => distribute(Justify::Start, false, free, line.len(), backwards, 0.0),
                how => distribute(how, st.safety[3] == 1, free, line.len(), backwards, left),
            };
            let mut above = [f32::NEG_INFINITY; 2];
            let mut below = [f32::NEG_INFINITY; 2];
            for it in list.iter().filter(|it| !it.gone) {
                if let Some((k, line)) = level(it, row) {
                    above[k] = above[k].max(line);
                    below[k] = below[k].max(it.h + it.around(true) - line);
                }
            }
            for k in line.clone() {
                let it = &mut items[k];
                let (before, after) = it.autos(down);
                let (before, after) = (if before { share } else { 0.0 }, if after { share } else { 0.0 });
                let along = it.around(down) + if row { it.w } else { it.h } + before + after;
                let outer = it.around(row) + if row { it.h } else { it.w };
                let spare = cross - outer;
                let start = if st.flex_wrap_reverse { spare } else { 0.0 };
                // An item may write the other way than its container does.
                let own_start = if down && children[it.i].style.rtl != st.rtl { spare - start } else { start };
                let (at_left, at_right) = if down && turned { (spare, 0.0) } else { (0.0, spare) };
                let c = &mut children[it.i];
                let (c0, c1) = it.autos(row);
                let mut pushed = (0.0, 0.0);
                let off = if c0 || c1 {
                    let each = if spare > 0.0 { spare / f32::from(u8::from(c0) + u8::from(c1)) } else { 0.0 };
                    pushed = (if c0 { each } else { 0.0 }, if c1 { each } else { 0.0 });
                    if spare > 0.0 { 0.0 } else { start }
                } else if it.safe && spare < 0.0 {
                    start
                } else {
                    match it.align {
                        Align::Center => spare / 2.0,
                        Align::FlexEnd => spare,
                        Align::Start => start,
                        Align::End => spare - start,
                        Align::SelfStart => own_start,
                        Align::SelfEnd => spare - own_start,
                        Align::Left => at_left,
                        Align::Right => at_right,
                        Align::Baseline | Align::LastBaseline => match level(it, row) {
                            // Its baseline is level with the others', and they stand together at their side.
                            Some((k, line)) => {
                                let from_top = if (k == 0) != turned { above[k] - line } else { cross - below[k] - line };
                                if turned { cross - outer - from_top } else { from_top }
                            }
                            None if it.align == Align::Baseline => start,
                            None => spare - start,
                        },
                        _ => 0.0,
                    }
                };
                // From along and across the flow to left and top.
                let main = if mirrored { room - pos - along } else { pos };
                let side = at + off;
                let side = if turned { inner - side - outer - pushed.0 - pushed.1 } else { side };
                let (dx, dy) = if row { (main + before, side + pushed.0) } else { (side + pushed.0, main + before) };
                c.m = it.m;
                if row {
                    c.m[3] += before;
                    c.m[1] += after;
                    c.m[0] += pushed.0;
                    c.m[2] += pushed.1;
                } else {
                    c.m[0] += before;
                    c.m[2] += after;
                    c.m[3] += pushed.0;
                    c.m[1] += pushed.1;
                }
                // It was laid out with its margin edge at the left, and its border edge at the top.
                if it.gone {
                    (c.x, c.y) = (cx + dx, cy + dy);
                } else if !self.measuring || it.laid.is_some() {
                    shift(c, cx + dx, cy + dy + it.m[0]);
                }
                let border_top = cy + dy + it.m[0];
                let bottom = border_top + it.h + it.edge[1];
                let lies = |b: Option<f32>, laid: Option<f32>| if self.measuring && it.laid.is_none() { b.map(|b| b + border_top) } else { laid };
                let own = baselines(c);
                let own = (lies(it.seen.first, own.0), lies(it.seen.last, own.1));
                own_lines[k] = (own.0.unwrap_or(bottom), own.1.unwrap_or(bottom));
                pos += along + gap + between;
            }
            at += cross + line_gap + apart;
        }
        // 8.5: the container's first baseline is one that items of its first line share, else that of
        // the first item, first as they are seen; its last one likewise.
        let end = |last: bool| {
            let line = if last != st.flex_wrap_reverse { lines.last() } else { lines.first() }?;
            let mut there = line.clone().filter(|&k| !items[k].gone);
            let shares = |kind: Option<bool>| line.clone().find(|&k| level(&items[k], row).is_some_and(|s| kind.is_none_or(|last| s.0 == usize::from(last))));
            let sharing = shares(Some(last)).or_else(|| shares(None));
            let k = sharing.or_else(|| if last != backwards { there.next_back() } else { there.next() })?;
            Some(if last { own_lines[k].1 } else { own_lines[k].0 })
        };
        (b.baseline, b.last_baseline) = (end(false), end(true));

        // ── children that are placed absolutely stand where an only item would (4.1) ──
        let height = if row { inner } else { room };
        for c in children.iter_mut().filter(|c| c.style.is_abs()) {
            let s = &c.style;
            let along = match st.justify_content {
                Justify::Left | Justify::Right if down => distribute(Justify::Start, false, 1.0, 1, backwards, 0.0).0,
                how => distribute(how, false, 1.0, 1, backwards, if row && mirrored { 1.0 } else { 0.0 }).0,
            };
            let (align, safety) = if s.align_self == Align::Auto { (st.align_items, st.safety[1]) } else { (s.align_self, s.safety[2]) };
            let start = if st.flex_wrap_reverse { 1.0 } else { 0.0 };
            let across = match align {
                Align::Center => 0.5,
                Align::FlexEnd => 1.0,
                Align::Start | Align::SelfStart | Align::Left | Align::Baseline => start,
                Align::End | Align::SelfEnd | Align::Right | Align::LastBaseline => 1.0 - start,
                _ => 0.0,
            };
            let across = if down && s.rtl != st.rtl && matches!(align, Align::SelfStart | Align::SelfEnd) { 1.0 - across } else { across };
            let along = if mirrored { 1.0 - along } else { along };
            let across = if turned { 1.0 - across } else { across };
            let (x, y) = if row { (along, across) } else { (across, along) };
            let safe = if row { (st.safety[3] == 1, safety == 1) } else { (safety == 1, st.safety[3] == 1) };
            c.static_pos = (cx + x * cw, cy + y * height);
            c.anchor = Anchor { part: [x, y], room: [safe.0.then_some(cw), safe.1.then_some(height)] };
        }
        b.children = children;
        if row { inner } else { room }
    }
}

#[cfg(test)]
mod tests {
    use crate::paint::shots::*;

    type Box4 = (usize, usize, usize, usize);

    /// Where the red, the blue and the green box of a page are: (left, top, width, height).
    #[track_caller]
    fn boxes(html: &str) -> Vec<Box4> {
        let s = shot(html);
        [RED, BLUE, LIME].iter().filter_map(|&c| s.bounds(c)).collect()
    }

    /// A flex container styled so, with up to three items styled so: red, blue and green.
    #[track_caller]
    fn flex(style: &str, items: &[&str]) -> Vec<Box4> {
        let items: String = items.iter().zip(["#f00", "#00f", "#0f0"]).map(|(s, c)| format!("<div style='background:{c};{s}'></div>")).collect();
        boxes(&format!("<div style='display:flex;{style}'>{items}</div>"))
    }

    const PIC: &str = "data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%2240%22 height=%2220%22%3E%3Crect width=%22100%25%22 height=%22100%25%22 fill=%22red%22/%3E%3C/svg%3E";

    #[test]
    fn room_is_shared_until_every_limit_is_kept() {
        let widths = |a: &str, b: &str, c: &str| { let v = flex("width:300px;height:10px", &[a, b, c]); (v[0].2, v[1].2, v[2].2) };
        // One item held back by its limit leaves more to the others, which then meet theirs.
        assert_eq!(widths("flex:1;max-width:40px", "flex:1;max-width:120px", "flex:1"), (40, 120, 140));
        assert_eq!(widths("flex:1;min-width:200px", "flex:1", "flex:3"), (200, 25, 75));
        // Factors that come to less than one leave some of the room, and shrink by only so much.
        assert_eq!(widths("flex:.2 0 0px", "flex:.3 0 0px", "width:100px"), (40, 60, 100));
        assert_eq!(widths("flex:0 .25 200px", "flex:0 .25 200px", "flex:none;width:100px"), (150, 150, 100));
        // Items shrink by what they start from: the wider ones give more.
        assert_eq!(widths("flex:0 1 300px", "flex:0 1 100px", "flex:none;width:100px"), (150, 50, 100));
    }

    #[test]
    fn a_column_shares_its_height_as_a_row_shares_its_width() {
        let heights = |a: &str, b: &str| { let v = flex("flex-direction:column;width:50px;height:200px", &[a, b]); (v[0].3, v[1].3) };
        assert_eq!(heights("flex:1", "flex:3"), (50, 150));
        assert_eq!(heights("height:300px", "height:100px"), (150, 50));
        assert_eq!(heights("flex:1;max-height:30px", "flex:1"), (30, 170));
        assert_eq!(heights("flex-basis:25%", "flex:1"), (50, 150));
        // The height may come from a limit.
        let v = flex("flex-direction:column;width:50px;min-height:100px", &["height:20px", "flex:1"]);
        assert_eq!((v[0].3, v[1].3), (20, 80));
        let v = flex("flex-direction:column;width:50px;max-height:100px", &["height:100px", "height:300px"]);
        assert_eq!((v[0].3, v[1].3), (25, 75));
    }

    #[test]
    fn an_item_is_not_squeezed_below_its_content() {
        // Flexbox 1, 4.5.
        let item = |style: &str, inner: &str| boxes(&format!("<div style='display:flex;width:100px;height:20px'><div style='background:#f00;{style}'><div style='{inner}'></div></div><div style='width:100px;background:#00f'></div></div>"))[0].2;
        assert_eq!(item("width:200px", "width:80px"), 80);
        assert_eq!(item("width:60px", "width:80px"), 60);
        assert_eq!(item("width:200px;min-width:0", "width:20px"), 67);
        assert_eq!(item("width:200px;overflow:hidden", "width:80px"), 67);
        assert_eq!(item("width:200px;max-width:70px", "width:80px"), 70);
        // Down a column too.
        let tall = |style: &str| boxes(&format!("<div style='display:flex;flex-direction:column;width:50px;height:100px'><div style='background:#f00;{style}'><div style='height:80px'></div></div><div style='height:100px;background:#00f'></div></div>"))[0].3;
        assert_eq!((tall("height:200px"), tall("height:200px;min-height:0"), tall("flex:1 1 0px")), (80, 67, 80));
    }

    #[test]
    fn the_basis_may_be_the_content() {
        let first = |style: &str| boxes(&format!("<div style='display:flex;width:300px;height:10px'><div style='background:#f00;{style}'><div style='width:70px'></div></div></div>"))[0].2;
        assert_eq!((first("width:100px"), first("width:100px;flex-basis:content"), first("width:100px;flex-basis:max-content"), first("flex-basis:50%")), (100, 70, 70, 150));
        // A share of a height nobody knows is as good as "content".
        let v = boxes("<div style='display:flex;flex-direction:column;width:20px'><div style='flex-basis:50%;background:#f00'><div style='height:30px'></div></div></div>");
        assert_eq!(v[0].3, 30);
    }

    #[test]
    fn lines_are_packed_and_stretched() {
        let items = ["width:60px;height:10px", "width:60px;height:20px"];
        let tops = |style: &str| { let v = flex(&format!("flex-wrap:wrap;width:100px;height:100px;{style}"), &items); (v[0].1, v[1].1) };
        assert_eq!(tops(""), (0, 45));
        assert_eq!(tops("align-content:flex-start"), (0, 10));
        assert_eq!(tops("align-content:flex-end"), (70, 80));
        assert_eq!(tops("align-content:center"), (35, 45));
        assert_eq!(tops("align-content:space-between"), (0, 80));
        assert_eq!(tops("align-content:space-around"), (18, 63));
        assert_eq!(tops("align-content:end;flex-wrap:wrap-reverse"), (90, 70));
        assert_eq!(tops("align-content:start;flex-wrap:wrap-reverse"), (20, 0));
        // A container that may wrap has lines even when there is only one.
        let one = |style: &str| flex(&format!("width:100px;height:100px;{style}"), &["width:10px;height:10px;align-self:flex-end"])[0].1;
        assert_eq!((one(""), one("flex-wrap:wrap"), one("flex-wrap:wrap;align-content:flex-start")), (90, 90, 0));
        // Columns wrap side by side.
        let v = flex("flex-flow:column wrap;width:100px;height:50px", &["width:10px;height:30px", "width:10px;height:30px"]);
        assert_eq!((v[0].0, v[1].0), (0, 50));
    }

    #[test]
    fn start_is_not_flex_start_when_the_flow_runs_backwards() {
        let left = |style: &str| flex(&format!("width:100px;height:10px;{style}"), &["width:20px;height:10px"])[0].0;
        assert_eq!((left("justify-content:start"), left("justify-content:end")), (0, 80));
        assert_eq!((left("flex-direction:row-reverse"), left("flex-direction:row-reverse;justify-content:flex-end")), (80, 0));
        assert_eq!((left("flex-direction:row-reverse;justify-content:start"), left("flex-direction:row-reverse;justify-content:end")), (0, 80));
        assert_eq!((left("flex-direction:row-reverse;justify-content:left"), left("flex-direction:row-reverse;justify-content:right")), (0, 80));
        // Right to left the row starts at the right.
        assert_eq!((left("direction:rtl"), left("direction:rtl;justify-content:flex-end"), left("direction:rtl;justify-content:left")), (80, 0, 0));
        assert_eq!((left("direction:rtl;flex-direction:row-reverse"), left("direction:rtl;flex-direction:column")), (0, 80));
        let top = |style: &str| flex(&format!("width:100px;height:100px;flex-wrap:wrap-reverse;align-content:stretch;{style}"), &["width:20px;height:20px"])[0].1;
        assert_eq!((top("align-items:flex-start"), top("align-items:start"), top("align-items:flex-end"), top("align-items:end")), (80, 0, 0, 80));
    }

    #[test]
    fn what_does_not_fit_sticks_out_where_it_is_asked_to() {
        // An item 100 wide in a row 60 wide that is 50 from the left.
        let left = |style: &str| flex(&format!("margin-left:50px;width:60px;height:10px;{style}"), &["flex:none;width:100px"])[0].0;
        assert_eq!((left("justify-content:center"), left("justify-content:safe center"), left("justify-content:unsafe center")), (30, 50, 30));
        assert_eq!((left("justify-content:flex-end"), left("justify-content:safe flex-end"), left("justify-content:space-around")), (10, 50, 50));
        let top = |style: &str| flex(&format!("margin-top:50px;width:60px;height:10px;{style}"), &["width:10px;height:30px"])[0].1;
        assert_eq!((top("align-items:center"), top("align-items:safe center"), top("align-items:flex-end"), top("align-items:safe flex-end")), (40, 50, 30, 50));
    }

    #[test]
    fn baselines_are_level() {
        // Boxes with a line of their own, the text of which nobody sees.
        let row = |style: &str, a: &str, b: &str| {
            boxes(&format!(
                "<div style='display:flex;align-items:baseline;width:200px;line-height:20px;color:transparent;{style}'><div style='background:#f00;{a}'>x</div><div style='background:#00f;{b}'>x</div></div>"
            ))
        };
        let v = row("", "", "padding-top:30px");
        assert_eq!((v[0].1, v[1].1), (30, 0));
        let v = row("height:100px;align-items:last baseline", "", "padding-bottom:30px");
        assert_eq!((v[0].1 + v[0].3, v[1].1 + v[1].3), (70, 100));
        // A box without text stands on the line.
        let v = boxes("<div style='display:flex;align-items:baseline;line-height:20px'><div style='width:10px;height:40px;background:#f00'></div><div style='width:10px;height:10px;background:#00f'></div></div>");
        assert_eq!((v[0].1, v[1].1), (0, 30));
    }

    #[test]
    fn a_stretched_height_can_be_shared_out() {
        // 9.8: the height an item is stretched to counts as known to what is inside it.
        let v = boxes("<div style='display:flex;width:100px;height:80px'><div style='width:20px'><div style='height:50%;background:#f00'></div></div></div>");
        assert_eq!(v[0].3, 40);
        // Also where it is the tallest item that sets it.
        let v = boxes("<div style='display:flex;width:100px'><div style='width:20px'><div style='height:50%;background:#f00'></div></div><div style='width:20px;height:60px;background:#00f'></div></div>");
        assert_eq!(v[0].3, 30);
        // And the height a column gives an item, if its own is known.
        let v = boxes("<div style='display:flex;flex-direction:column;width:20px;height:100px'><div style='flex:1'><div style='height:50%;background:#f00'></div></div></div>");
        assert_eq!(v[0].3, 50);
        // Row in column in row.
        let v = boxes("<div style='display:flex;height:100px'><div style='display:flex;flex-direction:column;width:50px'><div style='flex:1;display:flex'><div style='width:10px;background:#f00'></div></div><div style='height:20px;background:#00f'></div></div></div>");
        assert_eq!((v[0].3, v[1].1), (80, 80));
    }

    #[test]
    fn pictures_keep_their_shape() {
        let pic = |style: &str, img: &str| boxes(&format!("<div style='display:flex;{style}'><img src='{PIC}' style='{img}'></div>"))[0];
        // Stretched to a height that is known, the width follows.
        assert_eq!(pic("width:300px;height:60px", ""), (0, 0, 120, 60));
        assert_eq!(pic("width:300px;height:60px;align-items:flex-start", ""), (0, 0, 40, 20));
        assert_eq!(pic("width:300px;align-items:flex-start", "height:40px"), (0, 0, 80, 40));
        assert_eq!(pic("width:300px;align-items:flex-start", "flex:0 0 100px"), (0, 0, 100, 50));
        assert_eq!(pic("width:300px;flex-direction:column", ""), (0, 0, 300, 150));
        assert_eq!(pic("width:300px;flex-direction:column;align-items:center", ""), (130, 0, 40, 20));
        assert_eq!(pic("width:300px;flex-direction:column;align-items:flex-start", "max-height:10px"), (0, 0, 20, 10));
        // A drawing in the page that says its size is not stretched either.
        let svg = |style: &str, has: &str| boxes(&format!("<div style='display:flex;{style}'><svg {has} viewBox='0 0 16 16'><rect width='16' height='16' fill='red'/></svg></div>"))[0];
        assert_eq!(svg("width:300px;height:60px", "width='16' height='16'"), (0, 0, 16, 16));
        assert_eq!(svg("width:300px;height:60px;font-size:20px", "width='1em' height='1em'"), (0, 0, 20, 20));
        assert_eq!(svg("width:300px;height:60px", "width='16' height='16' style='width:32px;height:32px'"), (0, 0, 32, 32));
        // Down a column the height is what is shared, and the width goes with it.
        assert_eq!(pic("width:300px;height:50px;flex-direction:column;align-items:flex-start", "flex:1"), (0, 0, 100, 50));
        // A limit of the height is one of the width.
        assert_eq!(boxes("<div style='display:flex;flex-direction:column;float:left'><div style='min-height:90px;aspect-ratio:1;padding:5px;background:#f00'></div></div>"), [(0, 0, 100, 100)]);
        // So does a box with an aspect ratio.
        assert_eq!(flex("width:300px;align-items:flex-start", &["height:30px;aspect-ratio:2"])[0], (0, 0, 60, 30));
        assert_eq!(flex("width:300px;height:50px", &["aspect-ratio:1"])[0], (0, 0, 50, 50));
        assert_eq!(flex("width:300px;flex-direction:column;align-items:flex-start", &["width:30px;aspect-ratio:1/2"])[0], (0, 0, 30, 60));
    }

    #[test]
    fn automatic_margins_share_the_room() {
        let v = flex("width:100px;height:50px", &["width:20px;height:10px;margin:auto 0 0 auto", "width:20px;height:10px;margin:auto"]);
        assert_eq!((v[0].0, v[0].1, v[1].0, v[1].1), (20, 40, 60, 20));
        // Down a column all of them do, not only the first.
        let v = flex("flex-direction:column;width:50px;height:100px", &["height:20px;margin-top:auto", "height:20px;margin-top:auto"]);
        assert_eq!((v[0].1, v[1].1), (30, 80));
        // There is nothing to share where there is no room.
        let v = flex("margin-left:50px;width:20px", &["flex:none;width:60px;height:10px;margin-left:auto"]);
        assert_eq!(v[0].0, 50);
    }

    #[test]
    fn order_counts_for_painting_too() {
        let two = |a: &str, b: &str| boxes(&format!("<div style='display:flex'><div style='width:50px;height:10px;background:#f00;margin-right:-50px;{a}'></div><div style='width:50px;height:10px;background:#00f;margin-right:-50px;{b}'></div></div>"));
        // The blue one covers the red one, unless it comes first or the red one is lifted.
        assert_eq!(two("", "").len(), 1);
        assert_eq!(shot("<div style='display:flex'><div style='width:50px;height:10px;background:#f00;margin-right:-50px;order:1'></div><div style='width:50px;height:10px;background:#00f;margin-right:-50px'></div></div>").px(5, 5), RED);
        assert_eq!(shot("<div style='display:flex'><div style='width:50px;height:10px;background:#f00;margin-right:-50px;z-index:1'></div><div style='width:50px;height:10px;background:#00f'></div></div>").px(5, 5), RED);
        // An item is painted whole: what is in the first does not show through the second.
        assert_eq!(shot("<div style='display:flex'><div style='width:50px;margin-right:-50px'><span style='display:inline-block;width:50px;height:10px;background:#f00'></span></div><div style='width:50px;background:#00f'></div></div>").px(5, 5), BLUE);
    }

    #[test]
    fn a_child_placed_absolutely_starts_where_an_only_item_would() {
        let at = |style: &str, own: &str| { let v = boxes(&format!("<div style='position:relative;display:flex;width:100px;height:100px;{style}'><div style='position:absolute;width:20px;height:10px;background:#f00;{own}'></div></div>")); (v[0].0, v[0].1) };
        assert_eq!(at("", ""), (0, 0));
        assert_eq!(at("justify-content:center;align-items:center", ""), (40, 45));
        assert_eq!(at("justify-content:flex-end", "align-self:flex-end"), (80, 90));
        assert_eq!(at("flex-direction:column;justify-content:flex-end;align-items:center", ""), (40, 90));
        assert_eq!(at("flex-direction:row-reverse", ""), (80, 0));
        assert_eq!(at("justify-content:center;align-items:center", "left:5px"), (5, 45));
        assert_eq!(at("display:grid;justify-items:end;align-items:center", ""), (80, 45));
    }

    #[test]
    fn a_collapsed_item_leaves_only_the_height_of_its_line() {
        let v = boxes("<div style='display:flex;width:100px'><div style='width:50px;height:60px;visibility:collapse'></div><div style='width:20px;background:#00f'></div></div>");
        assert_eq!(v[0], (0, 0, 20, 60));
    }

    #[test]
    fn widths_may_come_from_the_content() {
        let w = |style: &str| boxes(&format!("<div style='width:100px'><div style='height:10px;background:#f00;{style}'><div style='display:inline-block;width:30px'></div><div style='display:inline-block;width:40px'></div></div></div>").replace("><div style='display:inline-block;width:40px", "> <div style='display:inline-block;width:40px"))[0].2;
        assert_eq!((w(""), w("width:min-content")), (100, 40));
        assert!((71..90).contains(&w("width:max-content")) && w("width:fit-content") == w("width:max-content"));
        assert_eq!(w("width:10px;min-width:min-content"), 40);
        assert_eq!(w("max-width:min-content"), 40);
    }

    #[test]
    fn a_container_is_as_wide_as_its_items_need() {
        // 9.9.1: such that each item comes to what it would be by itself, once the room is shared.
        let w = |own: &str, a: &str, b: &str| boxes(&format!("<div style='display:flex;height:10px;background:#f00;{own}'><div style='{a}'></div><div style='{b}'></div></div>"))[0].2;
        assert_eq!(w("width:max-content", "width:30px", "width:50px"), 80);
        assert_eq!(w("width:max-content", "width:100px;flex:1 0 25px", "width:100px;flex:2 0 50px"), 300);
        assert_eq!(w("width:max-content", "width:50px;flex:none", "flex:0 0 100px"), 150);
        assert_eq!(w("width:max-content;column-gap:10px", "width:30px", "width:50px"), 90);
        assert_eq!(w("width:min-content;flex-wrap:wrap", "width:30px", "width:50px"), 50);
        // 9.9.2: columns that wrap stand side by side.
        assert_eq!(w("width:max-content;height:100px;flex-flow:column wrap", "width:30px;height:60px", "width:50px;height:60px"), 80);
    }

    #[test]
    fn shares_of_a_height_count_for_widths() {
        // The picture is as tall as the item is stretched to, and the item as wide as the picture.
        let v = boxes(&format!("<div style='display:flex;height:60px'><div style='flex:none'><img src='{PIC}' style='height:100%;display:block'></div><div style='width:10px;background:#00f'></div></div>"));
        assert_eq!((v[0], v[1].0), ((0, 0, 120, 60), 120));
        // A picture no wider than its item does not hold the item open.
        let v = boxes(&format!("<div style='display:flex;width:100px;align-items:flex-start'><div style='width:30px'><img src='{PIC}' style='max-width:100%;display:block'></div><div style='width:10px;height:10px;background:#00f'></div></div>"));
        assert_eq!((v[0], v[1].0), ((0, 0, 30, 15), 30));
        // An item that is not stretched has no height to take shares of.
        let v = boxes("<div style='display:flex;width:100px'><div style='margin:auto'><div style='height:100%;width:50px;background:#f00'></div><div style='height:50px;width:50px;background:#00f'></div></div></div>");
        assert_eq!(v, [(25, 0, 50, 50)]);
    }

    #[test]
    fn tables_are_items_too() {
        // No less wide or tall than its cells need, whatever it says.
        let table = |flex: &str, style: &str| boxes(&format!("<div style='display:flex;{flex}'><div style='display:table;background:#f00;{style}'><div style='display:table-cell'><div style='width:50px;height:40px'></div></div></div></div>"))[0];
        assert_eq!(table("width:300px", "").2, 50);
        assert_eq!(table("width:20px", "").2, 50);
        assert_eq!(table("width:20px", "min-width:80px").2, 80);
        assert_eq!(table("width:100px;height:10px", "").3, 40);
        assert_eq!(table("width:100px;height:90px", "").3, 90);
        assert_eq!(table("width:100px;height:0;flex-direction:column", "min-height:0").3, 40);
        assert_eq!(table("width:100px;flex-direction:column", "height:70px").3, 70);
        // One of a fixed layout that asks for a share of its item makes the item take all it can.
        assert_eq!(boxes("<div style='display:flex;width:300px'><div><div style='display:table;table-layout:fixed;width:100%;height:30px;background:#f00'></div></div></div>"), [(0, 0, 300, 30)]);
    }

    #[test]
    fn a_grid_stands_on_the_baseline_of_its_first_row() {
        let v = boxes("<div style='display:flex;align-items:baseline;line-height:0'><div style='width:10px;height:20px;background:#f00'></div><div style='display:grid;grid-template-columns:auto auto;align-items:baseline;gap:5px'><div style='align-self:start;width:10px;height:10px'></div><div style='width:10px;height:40px;background:#00f'></div><div style='height:30px'></div></div></div>");
        assert_eq!(v, [(0, 20, 10, 20), (25, 0, 10, 40)]);
    }

    #[test]
    fn a_wrapping_column_is_as_wide_as_its_lines() {
        let items = "<div style='width:50px;height:100px'></div><div style='width:50px;height:100px'></div>";
        for style in ["height:100px", "max-height:100px"] {
            assert_eq!(boxes(&format!("<div style='display:flex;flex-flow:column wrap;width:max-content;background:#f00;{style}'>{items}</div>"))[0], (0, 0, 100, 100), "{style}");
        }
    }

    #[test]
    fn heights_may_come_from_the_content() {
        let h = |style: &str| boxes(&format!("<div style='width:50px;background:#f00;{style}'><div style='height:40px'></div></div>"))[0].3;
        assert_eq!((h("height:0;min-height:max-content"), h("height:200px;max-height:min-content"), h("height:60px;min-height:min-content")), (40, 40, 60));
        assert_eq!((h("display:flex;height:0;min-height:max-content"), h("display:flex;height:200px;max-height:fit-content")), (40, 40));
    }

    #[test]
    fn the_flexible_boxes_of_2009_still_work() {
        let v = boxes("<div style='display:-webkit-box;-webkit-box-align:center;width:100px;height:50px'><div style='width:20px;height:10px;background:#f00;-webkit-box-ordinal-group:2'></div><div style='-webkit-box-flex:1;height:10px;background:#00f'></div></div>");
        assert_eq!(v, [(80, 20, 20, 10), (0, 20, 80, 10)]);
        let v = boxes("<div style='display:-webkit-box;-webkit-box-orient:vertical;-webkit-box-pack:end;width:100px;height:50px'><div style='height:10px;background:#f00'></div></div>");
        assert_eq!(v, [(0, 40, 100, 10)]);
        // Unless a few lines of text are what is asked for.
        let v = boxes("<div style='display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden;width:20px;font:10px/10px Arial;background:#f00;color:#f00'>a<br>b<br>c<br>d</div>");
        assert_eq!(v, [(0, 0, 20, 20)]);
    }

    #[test]
    fn a_shorthand_resets_what_it_does_not_say() {
        let v = flex("flex-direction:column;flex-flow:wrap;width:100px", &["width:20px;height:10px", "width:20px;height:10px"]);
        assert_eq!((v[1].0, v[1].1), (20, 0));
    }

    #[test]
    fn deep_nesting_is_not_dear() {
        // Laying a level out twice for each time the level around it is laid out would never end here.
        for style in ["display:flex", "display:flex;flex-direction:column", "display:grid", "display:flex;flex-wrap:wrap;align-items:center"] {
            let html = format!("{}<div style='width:10px;height:10px;background:#f00'></div>{}", format!("<div style='{style}'>").repeat(40), "</div>".repeat(40));
            let start = std::time::Instant::now();
            assert_eq!(boxes(&html)[0].3, 10);
            assert!(start.elapsed().as_secs() < 20, "{style} took {:?}", start.elapsed());
        }
        let html = format!("{}<div style='width:10px;height:10px;background:#f00'></div>{}", "<div style='display:flex'><div style='display:flex;flex-direction:column'>".repeat(30), "</div></div>".repeat(30));
        let start = std::time::Instant::now();
        assert_eq!(boxes(&html)[0].3, 10);
        assert!(start.elapsed().as_secs() < 20, "rows in columns took {:?}", start.elapsed());
    }
}
