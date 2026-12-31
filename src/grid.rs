//! Grid layout: placing items on lines and areas, and sizing the tracks between them.

use super::*;
use crate::gridcss::{Bound, GridLine, Template, Track};

type T = Track<Size>;

/// An item's place: first track and number of tracks, for columns and for rows.
#[derive(Clone, Copy)]
struct Cell {
    /// Which child it is.
    i: usize,
    at: [usize; 2],
    span: [usize; 2],
}

/// The tracks of one direction.
struct Axis {
    tracks: Vec<T>,
    /// Tracks of an auto-fit repetition that nothing is in: they take no room, nor do their gaps.
    gone: Vec<bool>,
    gap: f32,
    sizes: Vec<f32>,
}

/// How much room there is for tracks.
#[derive(Clone, Copy, PartialEq)]
enum Room {
    /// As little as will do, to find the smallest size.
    Least,
    /// As much as they want.
    Most,
    Px(f32),
}

impl Room {
    fn px(self) -> Option<f32> {
        if let Room::Px(v) = self { Some(v) } else { None }
    }
}

/// What an item asks of the tracks it covers, margins and all.
#[derive(Clone, Copy)]
struct Ask {
    /// The size it can be squeezed to by an `auto` track.
    least: f32,
    min: f32,
    max: f32,
}

/// Where the columns and the rows of a grid container begin and end, in the document: for the developer tools.
pub fn shown_tracks(b: &LBox) -> Option<[Vec<(f32, f32)>; 2]> {
    let (t, st) = (b.tracks.as_ref()?, &b.style);
    let axis = |a: usize, room: f32, gap: Size, how: Justify, from: f32| {
        let sizes = t[a].clone();
        let axis = Axis { tracks: Vec::new(), gone: vec![false; sizes.len()], gap: gap.or0(room), sizes };
        let used = axis.sizes.iter().sum::<f32>() + axis.gap * (axis.sizes.len() as f32 - 1.0).max(0.0);
        let starts = axis.starts(room - used, how);
        starts.iter().zip(&axis.sizes).map(|(x, w)| (from + x, from + x + w)).collect::<Vec<_>>()
    };
    let mut cols = axis(0, b.w, st.gap.1, st.justify_content, 0.0);
    if st.rtl {
        cols.iter_mut().for_each(|c| *c = (b.w - c.1, b.w - c.0));
    }
    cols.iter_mut().for_each(|c| *c = (c.0 + b.x, c.1 + b.x));
    Some([cols, axis(1, b.h, st.gap.0, st.align_content, b.y)])
}

impl Axis {
    fn gaps(&self, at: usize, span: usize) -> f32 {
        let n = (at..at + span).filter(|&k| !self.gone[k]).count();
        self.gap * (n as f32 - 1.0).max(0.0)
    }
    /// The room from one track to another, the gaps between them included.
    fn area(&self, at: usize, span: usize) -> f32 {
        self.sizes[at..at + span].iter().sum::<f32>() + self.gaps(at, span)
    }
    fn total(&self) -> f32 {
        self.area(0, self.tracks.len())
    }

    /// Where each track starts, with spare room spread as the container's alignment says.
    fn starts(&self, spare: f32, how: Justify) -> Vec<f32> {
        let n = self.gone.iter().filter(|g| !**g).count() as f32;
        let (first, between) = match how {
            Justify::Center => (spare / 2.0, 0.0),
            Justify::End | Justify::FlexEnd | Justify::Right | Justify::LastBaseline => (spare, 0.0),
            Justify::Between if n > 1.0 && spare > 0.0 => (0.0, spare / (n - 1.0)),
            Justify::Around if spare > 0.0 => (spare / n / 2.0, spare / n),
            Justify::Evenly if spare > 0.0 => (spare / (n + 1.0), spare / (n + 1.0)),
            _ => (0.0, 0.0),
        };
        let mut at = first;
        self.sizes
            .iter()
            .zip(&self.gone)
            .map(|(s, gone)| {
                let here = at;
                if !gone {
                    at += s + self.gap + between;
                }
                here
            })
            .collect()
    }

    /// Size the tracks: `asks` has each item's first track, span and wishes.
    fn size(&mut self, asks: &[(usize, usize, Ask)], room: Room, stretch: bool) {
        let n = self.tracks.len();
        let whole = room.px();
        // A share of an unknown size is as good as `auto`.
        let known = |b: Bound<Size>| match b {
            Bound::Len(s) => match (s, whole) {
                (Size::Px(v), _) => Bound::Len(v.max(0.0)),
                (_, Some(w)) => s.resolve(w).map_or(Bound::Auto, |v| Bound::Len(v.max(0.0))),
                _ => Bound::Auto,
            },
            Bound::Fit(s) => match (s, whole) {
                (Size::Px(v), _) => Bound::Fit(v),
                (_, Some(w)) => s.resolve(w).map_or(Bound::Max, Bound::Fit),
                _ => Bound::Max,
            },
            Bound::Fr(f) => Bound::Fr(f),
            Bound::Auto => Bound::Auto,
            Bound::Min => Bound::Min,
            Bound::Max => Bound::Max,
        };
        let min: Vec<Bound<f32>> = self.tracks.iter().map(|t| known(t.min)).collect();
        let max: Vec<Bound<f32>> = self.tracks.iter().map(|t| known(t.max)).collect();
        let mut base: Vec<f32> = min.iter().map(|b| if let Bound::Len(v) = b { *v } else { 0.0 }).collect();
        let mut limit: Vec<f32> = max.iter().zip(&base).map(|(b, base)| if let Bound::Len(v) = b { v.max(*base) } else { f32::INFINITY }).collect();
        let flexible = |k: usize| matches!(max[k], Bound::Fr(_));
        // Items by how many tracks they cover, those over flexible tracks last.
        let mut order: Vec<&(usize, usize, Ask)> = asks.iter().collect();
        order.sort_by_key(|a| ((a.0..a.0 + a.1).any(flexible), a.1));
        for &&(at, span, ask) in &order {
            let over = at..at + span;
            let flex = over.clone().any(flexible);
            if span == 1 {
                let k = at;
                let least = if let Bound::Len(m) = max[k] { ask.least.min(m) } else { ask.least };
                base[k] = base[k].max(match min[k] {
                    Bound::Len(_) => 0.0,
                    Bound::Min => ask.min,
                    Bound::Max => ask.max,
                    _ if room == Room::Most && !flex => ask.max,
                    _ => least,
                });
                let wish = match max[k] {
                    Bound::Min => ask.min,
                    Bound::Auto | Bound::Max => ask.max,
                    Bound::Fit(m) => ask.max.min(m).max(ask.min),
                    _ => continue,
                };
                limit[k] = if limit[k].is_finite() { limit[k].max(wish) } else { wish };
                continue;
            }
            let gaps = self.gaps(at, span);
            // Tracks that content may push wider, of flexible ones only those if there are any.
            let open: Vec<usize> = over.clone().filter(|&k| !matches!(min[k], Bound::Len(_)) && !self.gone[k] && (!flex || flexible(k))).collect();
            if !open.is_empty() {
                let wish = if open.iter().any(|&k| matches!(min[k], Bound::Max)) || (room == Room::Most && !flex) {
                    ask.max
                } else if open.iter().any(|&k| matches!(min[k], Bound::Min)) {
                    ask.min
                } else {
                    let most: f32 = over.clone().map(|k| if let Bound::Len(m) = max[k] { m } else { f32::INFINITY }).sum::<f32>() + gaps;
                    ask.least.min(most)
                };
                let extra = wish - gaps - base[over.clone()].iter().sum::<f32>();
                if flex {
                    // Flexible tracks share it by their factors.
                    let f = |k: usize| if let Bound::Fr(f) = max[k] { f } else { 0.0 };
                    let sum: f32 = open.iter().map(|&k| f(k)).sum();
                    for &k in &open {
                        base[k] += extra.max(0.0) * if sum > 0.0 { f(k) / sum } else { 1.0 / open.len() as f32 };
                    }
                } else {
                    spread(extra, &open, &mut base, &limit, |k| matches!(max[k], Bound::Len(_)));
                }
            }
            let grow: Vec<usize> = over.clone().filter(|&k| matches!(max[k], Bound::Auto | Bound::Min | Bound::Max | Bound::Fit(_)) && !self.gone[k]).collect();
            if !flex && !grow.is_empty() {
                let wish = if grow.iter().all(|&k| matches!(max[k], Bound::Min)) { ask.min } else { ask.max };
                let now = |k: usize| if limit[k].is_finite() { limit[k] } else { base[k] };
                let extra = wish - gaps - over.map(now).sum::<f32>();
                let each = extra.max(0.0) / grow.len() as f32;
                let new: Vec<f32> = grow.iter().map(|&k| if let Bound::Fit(m) = max[k] { (now(k) + each).min(m.max(now(k))) } else { now(k) + each }).collect();
                grow.iter().zip(new).for_each(|(&k, v)| limit[k] = v);
            }
        }
        for k in 0..n {
            if self.gone[k] {
                (base[k], limit[k]) = (0.0, 0.0);
            }
            limit[k] = if limit[k].is_finite() && !flexible(k) { limit[k].max(base[k]) } else { base[k] };
        }
        let gaps = self.gaps(0, n);
        // Grow towards the limits with the room that is left.
        match room {
            Room::Px(w) => {
                let all: Vec<usize> = (0..n).collect();
                let extra = w - gaps - base.iter().sum::<f32>();
                spread(extra, &all, &mut base, &limit, |_| true);
            }
            Room::Most => base = limit,
            Room::Least => {}
        }
        // Flexible tracks share the rest.
        let factor = |k: usize| match max[k] {
            Bound::Fr(f) if !self.gone[k] => Some(f),
            _ => None,
        };
        if (0..n).any(|k| factor(k).is_some()) {
            // The size of 1fr that fills some room, given that no track gets less than its content.
            let share = |at: usize, span: usize, room: f32, base: &[f32]| -> f32 {
                let mut firm = vec![false; span];
                loop {
                    let (mut left, mut sum) = (room - self.gaps(at, span), 0.0);
                    for j in 0..span {
                        match factor(at + j).filter(|_| !firm[j]) {
                            Some(f) => sum += f,
                            None => left -= base[at + j],
                        }
                    }
                    let fr = left.max(0.0) / f32::max(sum, 1.0);
                    let mut again = false;
                    for j in 0..span {
                        if let Some(f) = factor(at + j).filter(|_| !firm[j]) {
                            if f * fr < base[at + j] - 0.001 {
                                firm[j] = true;
                                again = true;
                            }
                        }
                    }
                    if !again {
                        return fr;
                    }
                }
            };
            let fr = match room {
                Room::Px(w) => share(0, n, w, &base),
                Room::Least => 0.0,
                Room::Most => {
                    let own = (0..n).filter_map(|k| factor(k).map(|f| base[k] / f.max(1.0))).fold(0.0, f32::max);
                    asks.iter().filter(|a| (a.0..a.0 + a.1).any(|k| factor(k).is_some())).map(|a| share(a.0, a.1, a.2.max, &base)).fold(own, f32::max)
                }
            };
            for k in 0..n {
                if let Some(f) = factor(k) {
                    base[k] = base[k].max(f * fr);
                }
            }
        } else if let (true, Room::Px(w)) = (stretch, room) {
            // What nobody asked for goes to the tracks sized by content.
            let autos: Vec<usize> = (0..n).filter(|&k| matches!(max[k], Bound::Auto) && !self.gone[k]).collect();
            let extra = w - gaps - base.iter().sum::<f32>();
            if extra > 0.0 {
                autos.iter().for_each(|&k| base[k] += extra / autos.len() as f32);
            }
        }
        self.sizes = base;
    }
}

/// Share out room equally among tracks, none beyond its limit; if `stop` does not hold for a track
/// it takes part again once all are at theirs.
fn spread(mut extra: f32, open: &[usize], base: &mut [f32], limit: &[f32], stop: impl Fn(usize) -> bool) {
    let mut left: Vec<usize> = open.to_vec();
    while extra > 0.01 && !left.is_empty() {
        let each = extra / left.len() as f32;
        let mut next = Vec::new();
        for &k in &left {
            let add = each.min((limit[k] - base[k]).max(0.0));
            base[k] += add;
            extra -= add;
            if add >= each {
                next.push(k);
            }
        }
        if next.len() == left.len() {
            return;
        }
        left = next;
    }
    let beyond: Vec<usize> = open.iter().copied().filter(|&k| !stop(k)).collect();
    if extra > 0.01 && !beyond.is_empty() {
        beyond.iter().for_each(|&k| base[k] += extra / beyond.len() as f32);
    }
}

/// The lines a template has, with their names.
struct Lines {
    count: i32,
    names: Vec<(Rc<str>, i32)>,
}

impl Lines {
    /// The so-manieth line of a name, counting lines past the template as having every name.
    fn named(&self, name: &str, nth: i32) -> i32 {
        let mut found: Vec<i32> = self.names.iter().filter(|n| &*n.0 == name).map(|n| n.1).collect();
        found.sort_unstable();
        found.dedup();
        let (n, have) = (nth.abs(), found.len() as i32);
        match (nth > 0, n <= have) {
            (true, true) => found[n as usize - 1],
            (true, false) => self.count + n - have,
            (false, true) => found[(have - n) as usize],
            (false, false) => have - n,
        }
    }

    fn line(&self, l: &GridLine, end: bool) -> Option<i32> {
        match l {
            GridLine::Line(n) if *n > 0 => Some(n - 1),
            GridLine::Line(n) => Some(self.count + 1 + n),
            GridLine::Named(name, n) => Some(self.named(name, *n)),
            GridLine::Area(name) => {
                let edge = format!("{name}-{}", if end { "end" } else { "start" });
                match self.names.iter().find(|n| *n.0 == *edge) {
                    Some(n) => Some(n.1),
                    None => Some(self.named(name, 1)),
                }
            }
            _ => None,
        }
    }

    /// Where an item asks to go: its first track, if it says, and how many it covers.
    fn place(&self, start: &GridLine, end: &GridLine) -> (Option<i32>, i32) {
        match (self.line(start, false), self.line(end, true)) {
            (Some(a), Some(z)) => (Some(a.min(z)), (a - z).abs().max(1)),
            (Some(a), None) => {
                let n = match end {
                    GridLine::Span(n) => *n,
                    GridLine::Until(name, n) => {
                        let mut after: Vec<i32> = self.names.iter().filter(|x| x.0 == *name && x.1 > a).map(|x| x.1).collect();
                        after.sort_unstable();
                        after.get(*n as usize - 1).map_or(self.count.max(a) + n - after.len() as i32 - a, |z| z - a)
                    }
                    _ => 1,
                };
                (Some(a), n.clamp(1, 1000))
            }
            (None, Some(z)) => {
                let n = match start {
                    GridLine::Span(n) => *n,
                    GridLine::Until(name, n) => {
                        let mut before: Vec<i32> = self.names.iter().filter(|x| x.0 == *name && x.1 < z).map(|x| x.1).collect();
                        before.sort_unstable();
                        let at = before.len() as i32 - n;
                        if at >= 0 { z - before[at as usize] } else { z.min(0) - at }
                    }
                    _ => 1,
                };
                (Some(z - n.clamp(1, 1000)), n.clamp(1, 1000))
            }
            (None, None) => match (start, end) {
                (GridLine::Span(n), _) | (GridLine::Auto, GridLine::Span(n)) => (None, (*n).clamp(1, 1000)),
                _ => (None, 1),
            },
        }
    }
}

/// The cells that are taken, along the direction items flow in.
struct Taken {
    across: usize,
    rows: Vec<Vec<bool>>,
}

impl Taken {
    fn free(&self, row: usize, col: usize, rows: usize, cols: usize) -> bool {
        self.rows.iter().skip(row).take(rows).all(|r| r[col..col + cols].iter().all(|t| !t))
    }
    fn take(&mut self, row: usize, col: usize, rows: usize, cols: usize) {
        while self.rows.len() < row + rows {
            self.rows.push(vec![false; self.across]);
        }
        for r in &mut self.rows[row..row + rows] {
            r[col..col + cols].fill(true);
        }
    }
}

/// The template with `repeat(auto-fill)` written out for the room there is: tracks, line names,
/// and which tracks came from an `auto-fit`.
fn written_out(t: &Template<Size>, room: Option<f32>, gap: f32) -> (Vec<T>, Vec<(Rc<str>, i32)>, std::ops::Range<usize>) {
    let mut tracks = t.tracks.clone();
    let mut names: Vec<(Rc<str>, i32)> = t.names.iter().map(|(n, i)| (n.clone(), *i as i32)).collect();
    let Some(r) = &t.repeat else { return (tracks, names, 0..0) };
    let fixed = |t: &T| {
        let of = |b: &Bound<Size>| if let Bound::Len(s) = b { s.resolve(room.unwrap_or(0.0)) } else { None };
        match (of(&t.max), of(&t.min)) {
            (Some(a), b) => a.max(b.unwrap_or(0.0)),
            (None, b) => b.unwrap_or(0.0),
        }
    };
    let n = r.tracks.len();
    let count = match room {
        Some(room) => {
            let rest: f32 = tracks.iter().map(|t| fixed(t) + gap).sum();
            let each: f32 = r.tracks.iter().map(|t| fixed(t) + gap).sum();
            (((room + gap - rest) / each.max(1.0) + 0.001).floor() as usize).clamp(1, 1000 / n)
        }
        None => 1,
    };
    let more = count * n;
    names.iter_mut().filter(|x| x.1 as usize > r.at).for_each(|x| x.1 += more as i32);
    for i in 0..count {
        names.extend(r.names.iter().map(|(name, k)| (name.clone(), (r.at + i * n + k) as i32)));
    }
    tracks.splice(r.at..r.at, std::iter::repeat_n(&r.tracks, count).flatten().copied());
    (tracks, names, if r.fit { r.at..r.at + more } else { 0..0 })
}

impl Lay<'_> {
    /// Put the items of a grid on its tracks. `room` is the content box, as far as it is known.
    fn grid_place(&self, st: &Style, children: &[LBox], room: [Option<f32>; 2], gaps: [f32; 2], given: &Option<Vec<f32>>) -> (Vec<Cell>, [Axis; 2]) {
        let mut order: Vec<usize> = (0..children.len()).filter(|&i| !children[i].style.is_abs()).collect();
        order.sort_by_key(|&i| children[i].style.order);
        let templates = [&st.grid_columns, &st.grid_rows];
        let mut lists = Vec::new();
        for (a, t) in templates.into_iter().enumerate() {
            let (mut tracks, mut names, fit) = written_out(t, room[a], gaps[a]);
            if let (0, true, Some(g)) = (a, t.subgrid, given) {
                tracks = g.iter().map(|&w| Track { min: Bound::Len(Size::Px(w)), max: Bound::Len(Size::Px(w)) }).collect();
            }
            let own = tracks.len();
            if let Some(areas) = &st.grid_areas {
                for (n, b) in &areas.list {
                    names.push((format!("{n}-start").into(), b[a * 2] as i32));
                    names.push((format!("{n}-end").into(), b[a * 2 + 1] as i32));
                }
                let n = if a == 0 { areas.cols } else { areas.rows };
                let auto = &st.grid_auto[a];
                while tracks.len() < n {
                    tracks.push(auto[(tracks.len() - own) % auto.len()]);
                }
            }
            lists.push((tracks, names, fit));
        }
        let lines: Vec<Lines> = lists.iter_mut().map(|l| Lines { count: l.0.len() as i32, names: std::mem::take(&mut l.1) }).collect();
        // Each item's wishes as [columns, rows].
        let mut wants: Vec<[(Option<i32>, i32); 2]> = order
            .iter()
            .map(|&i| {
                let g = &children[i].style.grid_place;
                [lines[0].place(&g[0], &g[1]), lines[1].place(&g[2], &g[3])].map(|(a, n)| (a.map(|a| a.clamp(-500, 2000)), n))
            })
            .collect();
        // Lines before the first of the template move everything along.
        let before = [0, 1].map(|a| wants.iter().filter_map(|w| w[a].0).min().unwrap_or(0).min(0).unsigned_abs() as usize);
        wants.iter_mut().for_each(|w| w.iter_mut().zip(before).for_each(|(w, b)| w.0 = w.0.map(|v| v + b as i32)));
        // Items flow along `along`, a line of `across` at a time.
        let (across, along) = if st.grid_flow.0 { (1, 0) } else { (0, 1) };
        let most = wants.iter().map(|w| w[across].0.unwrap_or(0) + w[across].1).max().unwrap_or(1).max(1) as usize;
        let mut taken = Taken { across: most.max(lists[across].0.len() + before[across]), rows: Vec::new() };
        let mut spots: Vec<Option<(usize, usize)>> = vec![None; order.len()];
        let size = |w: &[(Option<i32>, i32); 2]| (w[along].1 as usize, w[across].1 as usize);
        for (w, spot) in wants.iter().zip(&mut spots) {
            if let (Some(r), Some(c)) = (w[along].0, w[across].0) {
                let (rows, cols) = size(w);
                taken.take(r as usize, c as usize, rows, cols);
                *spot = Some((r as usize, c as usize));
            }
        }
        let dense = st.grid_flow.1;
        let mut from: HashMap<usize, usize> = HashMap::default();
        for (w, spot) in wants.iter().zip(&mut spots) {
            let (Some(r), None) = (w[along].0, w[across].0) else { continue };
            let (rows, cols) = size(w);
            let r = r as usize;
            let start = if dense { 0 } else { from.get(&r).copied().unwrap_or(0) };
            let c = (start..).find(|&c| c + cols > taken.across || taken.free(r, c, rows, cols)).unwrap_or(0);
            if c + cols > taken.across {
                taken.across = c + cols;
                taken.rows.iter_mut().for_each(|r| r.resize(c + cols, false));
            }
            taken.take(r, c, rows, cols);
            from.insert(r, c + cols);
            *spot = Some((r, c));
        }
        let (mut row, mut col) = (0, 0);
        for (w, spot) in wants.iter().zip(&mut spots) {
            if spot.is_some() {
                continue;
            }
            let (rows, cols) = size(w);
            if dense {
                (row, col) = (0, 0);
            }
            if let Some(c) = w[across].0 {
                let c = c as usize;
                if c < col {
                    row += 1;
                }
                while !taken.free(row, c, rows, cols) {
                    row += 1;
                }
                col = c;
            } else {
                while col + cols > taken.across || !taken.free(row, col, rows, cols) {
                    col += 1;
                    if col + cols > taken.across {
                        (row, col) = (row + 1, 0);
                    }
                }
            }
            taken.take(row, col, rows, cols);
            *spot = Some((row, col));
            col += cols;
        }
        let cells: Vec<Cell> = order
            .iter()
            .zip(&wants)
            .zip(&spots)
            .map(|((&i, w), s)| {
                let (r, c) = s.unwrap_or((0, 0));
                let at = if along == 1 { [c, r] } else { [r, c] };
                Cell { i, at, span: [w[0].1 as usize, w[1].1 as usize] }
            })
            .collect();
        let mut it = lists.into_iter().enumerate().map(|(a, (list, _, fit))| {
            let need = cells.iter().map(|c| c.at[a] + c.span[a]).max().unwrap_or(0).max(before[a] + list.len());
            let auto = &st.grid_auto[a];
            let (b, n) = (before[a], list.len());
            // Tracks nobody described repeat the pattern of grid-auto-columns or -rows both ways.
            let tracks: Vec<T> = (0..need)
                .map(|k| match k {
                    k if k < b => auto[(auto.len() - 1) - (b - 1 - k) % auto.len()],
                    k if k < b + n => list[k - b],
                    k => auto[(k - b - n) % auto.len()],
                })
                .collect();
            let gone = (0..need).map(|k| k >= b && fit.contains(&(k - b)) && !cells.iter().any(|c| c.at[a] <= k && k < c.at[a] + c.span[a])).collect();
            Axis { sizes: vec![0.0; tracks.len()], tracks, gone, gap: gaps[a] }
        });
        let axes = [it.next().unwrap(), it.next().unwrap()];
        (cells, axes)
    }

    fn grid_asks(&mut self, children: &[LBox], cells: &[Cell]) -> Vec<(usize, usize, Ask)> {
        cells
            .iter()
            .map(|c| {
                let b = &children[c.i];
                let (min, max) = self.intrinsic_outer(b);
                let s = &b.style;
                let least = match (s.width, s.min_width) {
                    (_, Size::Px(m)) if s.width.is_auto() => m + s.margin[1].or0(0.0) + s.margin[3].or0(0.0) + if s.border_box { 0.0 } else { self.px_hextra(s, 0.0) },
                    (Size::Auto, _) if s.overflow != Overflow::Visible => self.px_hextra(s, 0.0) + s.margin[1].or0(0.0) + s.margin[3].or0(0.0),
                    _ => min,
                };
                (c.at[0], c.span[0], Ask { least: least.min(max), min, max })
            })
            .collect()
    }

    /// The narrowest and the widest a grid's content wants to be.
    pub(super) fn grid_intrinsic(&mut self, b: &LBox) -> (f32, f32) {
        let st = b.style.clone();
        let gaps = [st.gap.1.or0(0.0), st.gap.0.or0(0.0)];
        let (cells, [mut cols, _]) = self.grid_place(&st, &b.children, [None, None], gaps, &None);
        let asks = self.grid_asks(&b.children, &cells);
        let [least, most] = [Room::Least, Room::Most].map(|r| {
            cols.size(&asks, r, false);
            cols.total()
        });
        (least, most.max(least))
    }

    /// Lay out the items of a grid container. Returns the height of its content.
    pub(super) fn layout_grid(&mut self, b: &mut LBox, spec_h: Option<f32>, cb_h: Option<f32>) -> f32 {
        let st = b.style.clone();
        let (cx, cy, cw) = (b.x, b.y, b.w);
        let given = self.subgrid.take();
        let mut children = std::mem::take(&mut b.children);
        let mut gaps = [st.gap.1.or0(cw), st.gap.0.or0(spec_h.unwrap_or(0.0))];
        let given = given.filter(|_| st.grid_columns.subgrid).map(|(widths, gap)| {
            gaps[0] = gap;
            widths
        });
        let (cells, [mut cols, mut rows]) = self.grid_place(&st, &children, [Some(cw), spec_h], gaps, &given);
        let asks = self.grid_asks(&children, &cells);
        cols.size(&asks, Room::Px(cw), matches!(st.justify_content, Justify::Normal | Justify::Stretch));
        let xs = cols.starts(cw - cols.total(), st.justify_content);
        // Lay the items out in their columns, to learn how tall they are.
        let mut forced: Vec<Option<f32>> = Vec::with_capacity(cells.len());
        let mut copies: Vec<Option<LBox>> = Vec::with_capacity(cells.len());
        let mut asks = Vec::with_capacity(cells.len());
        // Items of which only a copy has been laid out.
        let mut only_seen: Vec<usize> = Vec::new();
        for cell in &cells {
            let c = &mut children[cell.i];
            let s = c.style.clone();
            let area = cols.area(cell.at[0], cell.span[0]);
            let justify = match s.justify_self {
                Align::Auto => st.justify_items,
                a => a,
            };
            let fw = if c.is_replaced() {
                None
            } else if s.width.is_auto() && matches!(justify, Align::Normal | Align::Stretch) && !s.margin[1].is_auto() && !s.margin[3].is_auto() {
                let w = area - self.px_hextra(&s, area) - s.margin[1].or0(area) - s.margin[3].or0(area);
                Some(self.clamp_w(&s, w.max(0.0), area))
            } else {
                self.shrink_width(c, area)
            };
            c.forced_h = None;
            copies.push(if s.height.is_auto() && !c.is_replaced() && height_sensitive(c) { Some(c.clone()) } else { None });
            let lend = s.grid_columns.subgrid.then(|| {
                let mut w = cols.sizes[cell.at[0]..cell.at[0] + cell.span[0]].to_vec();
                // The item's own edges come out of the outer tracks.
                let last = w.len() - 1;
                w[0] -= s.padding[3].or0(area) + s.bw(3) + s.margin[3].or0(area);
                w[last] -= s.padding[1].or0(area) + s.bw(1) + s.margin[1].or0(area);
                (w, cols.gap)
            });
            self.subgrid = lend.clone();
            match (copies.last(), fw) {
                // It is laid out again once its row is known: until then only its height is asked for,
                // of a copy, so that grids inside one another do not take twice as long at every level.
                (Some(Some(_)), Some(w)) if lend.is_none() => {
                    let m = self.measure(c, area, None, w, false);
                    (c.p, c.b, c.m) = ([0, 1, 2, 3].map(|i| s.padding[i].or0(area)), [0, 1, 2, 3].map(|i| s.bw(i)), [0, 1, 2, 3].map(|i| s.margin[i].or0(area)));
                    (c.x, c.y, c.w, c.h, c.baseline) = (c.m[3] + c.b[3] + c.p[3], c.b[0] + c.p[0], w, m.h, m.first);
                    only_seen.push(cell.i);
                }
                _ => self.layout_block(c, 0.0, area, None, 0.0, &mut Floats::new(), fw),
            }
            self.subgrid = None;
            forced.push(fw);
            let h = c.outer_h();
            asks.push((cell.at[1], cell.span[1], Ask { least: if s.overflow != Overflow::Visible && s.height.is_auto() && s.min_height.is_auto() && spec_h.is_some() { h.min(c.outer_h() - c.h) } else { h }, min: h, max: h }));
        }
        let vextra = b.p[0] + b.p[2] + b.b[0] + b.b[2];
        let least = st.min_height.resolve(cb_h.unwrap_or(0.0)).filter(|_| matches!(st.min_height, Size::Px(_)) || cb_h.is_some()).map(|m| if st.border_box { (m - vextra).max(0.0) } else { m });
        let stretch = matches!(st.align_content, Justify::Normal | Justify::Stretch);
        rows.size(&asks, spec_h.map_or(Room::Most, Room::Px), stretch);
        let mut tall = spec_h;
        if let (None, Some(m)) = (spec_h, least.filter(|m| *m > rows.total())) {
            rows.size(&asks, Room::Px(m), stretch);
            tall = Some(m);
        }
        // Grid 1, 7.2.1: a row that is a share of a height not yet known counts as "auto" while
        // the height is found, and is then that share of it.
        let shares = |t: &Track<Size>| [&t.min, &t.max].iter().any(|b| matches!(b, Bound::Len(Size::Pct(_) | Size::Calc(..)) | Bound::Fit(Size::Pct(_) | Size::Calc(..))));
        let mut found = None;
        if tall.is_none() && (st.grid_rows.tracks.iter().any(shares) || st.grid_rows.repeat.as_ref().is_some_and(|r| r.tracks.iter().any(shares)) || st.grid_auto[1].iter().any(shares)) {
            let total = rows.total();
            rows.size(&asks, Room::Px(total), stretch);
            (tall, found) = (Some(total), Some(total));
        }
        let ys = rows.starts(tall.map_or(0.0, |t| t - rows.total()), st.align_content);
        // Items on a shared baseline: row, item, and how far below the row's top it is.
        let mut level: Vec<(usize, usize, f32)> = Vec::new();
        for (k, cell) in cells.iter().enumerate() {
            let c = &mut children[cell.i];
            let s = c.style.clone();
            let area_w = cols.area(cell.at[0], cell.span[0]);
            let area_h = rows.area(cell.at[1], cell.span[1]);
            let align = match s.align_self {
                Align::Auto => st.align_items,
                a => a,
            };
            if matches!(align, Align::Normal | Align::Stretch) && s.height.is_auto() && !s.height_fit && !c.is_replaced() && s.aspect_ratio == 0.0 && !s.margin[0].is_auto() && !s.margin[2].is_auto() {
                let (least, most) = self.limits_h(&s, area_w, Some(area_h));
                let target = (area_h - (c.outer_h() - c.h)).max(0.0).clamp(least, most);
                if self.measuring && only_seen.contains(&cell.i) {
                    c.h = target;
                } else if (target - c.h).abs() > 0.5 || only_seen.contains(&cell.i) {
                    self.set_height(c, copies[k].take(), target, false, area_w, None, forced[k]);
                }
            } else if only_seen.contains(&cell.i) {
                if !self.measuring {
                    let h = c.h;
                    self.set_height(c, copies[k].take(), h, true, area_w, None, forced[k]);
                }
            } else if matches!(s.height, Size::Pct(_) | Size::Calc(..)) {
                // A share of the area, now that its height is known.
                self.layout_block(c, 0.0, area_w, Some(area_h), 0.0, &mut Floats::new(), forced[k]);
            }
            let justify = match s.justify_self {
                Align::Auto => st.justify_items,
                a => a,
            };
            let spare_w = area_w - c.outer_w();
            let dx = match (s.margin[3].is_auto(), s.margin[1].is_auto()) {
                (true, true) => spare_w / 2.0,
                (true, false) => spare_w,
                (false, true) => 0.0,
                _ => match justify {
                    Align::Center => spare_w / 2.0,
                    Align::End | Align::SelfEnd | Align::FlexEnd | Align::Right => spare_w,
                    _ => 0.0,
                },
            };
            let spare_h = area_h - c.outer_h();
            let dy = match (s.margin[0].is_auto(), s.margin[2].is_auto()) {
                (true, true) => spare_h / 2.0,
                (true, false) => spare_h,
                (false, true) => 0.0,
                _ => match align {
                    Align::Center => spare_h / 2.0,
                    Align::End | Align::SelfEnd | Align::FlexEnd | Align::LastBaseline => spare_h,
                    _ => 0.0,
                },
            };
            let top = cy + ys[cell.at[1]];
            let left = xs[cell.at[0]] + dx;
            shift(c, cx + if st.rtl { cw - left - c.outer_w() } else { left }, top + dy + c.m[0]);
            if align == Align::Baseline {
                // Its bottom edge stands in for one that it has not.
                let line = super::flex::baselines(c).0.unwrap_or(c.border_box().3);
                level.push((cell.at[1], cell.i, line - top));
            }
        }
        for &(row, i, line) in &level {
            let deepest = level.iter().filter(|l| l.0 == row).map(|l| l.2).fold(line, f32::max);
            if deepest > line {
                shift(&mut children[i], 0.0, deepest - line);
            }
        }
        // 10.6: the baseline that items of the first row share, else that of the first item; the last one likewise.
        let end = |last: bool| {
            let ends = |c: &&Cell| (c.at[1] + if last { c.span[1] - 1 } else { 0 }, c.at[0]);
            let first = if last { cells.iter().max_by_key(ends) } else { cells.iter().min_by_key(ends) }?;
            let row = ends(&first).0;
            let shared = level.iter().find(|l| l.0 == row).map(|l| l.1);
            let c = &children[shared.unwrap_or(first.i)];
            let own = super::flex::baselines(c);
            Some(if last && shared.is_none() { own.1 } else { own.0 }.unwrap_or(c.border_box().3))
        };
        (b.baseline, b.last_baseline) = (end(false), end(true));
        // Grid 1, 9.2: one that is placed absolutely stands as if it were alone in the content box.
        let height = tall.unwrap_or_else(|| rows.total());
        for c in children.iter_mut().filter(|c| c.style.is_abs()) {
            let s = &c.style;
            let (across, a) = if s.justify_self == Align::Auto { (st.justify_items, st.safety[4]) } else { (s.justify_self, s.safety[5]) };
            let (down, d) = if s.align_self == Align::Auto { (st.align_items, st.safety[1]) } else { (s.align_self, s.safety[2]) };
            let part = [across, down].map(|how| match how {
                Align::Center => 0.5,
                Align::End | Align::SelfEnd | Align::FlexEnd | Align::Right | Align::LastBaseline => 1.0,
                _ => 0.0,
            });
            let part = if st.rtl { [1.0 - part[0], part[1]] } else { part };
            c.static_pos = (cx + part[0] * cw, cy + part[1] * height);
            c.anchor = flex::Anchor { part, room: [(a == 1).then_some(cw), (d == 1).then_some(height)] };
        }
        b.children = children;
        let shown = |a: &Axis| a.sizes.iter().zip(&a.gone).filter(|(_, gone)| !**gone).map(|(s, _)| *s).collect();
        b.tracks = Some(Box::new([shown(&cols), shown(&rows)]));
        found.unwrap_or_else(|| rows.total())
    }
}

#[cfg(test)]
mod tests {
    use crate::paint::shots::*;

    /// Where the red item is in a grid styled so: (left, top, width, height).
    #[track_caller]
    fn item(grid: &str, item: &str) -> (usize, usize, usize, usize) {
        shot(&format!("<div style='display:grid;{grid}'><div style='background:#f00;{item}'></div></div>")).bounds(RED).expect("the item is nowhere")
    }

    #[test]
    fn items_go_to_the_lines_they_name() {
        // CSS Grid 1, 8.3: line-based placement.
        let three = "width:150px;grid-template-columns:[a] 50px [b] 50px [c] 50px [d];grid-template-rows:20px 20px";
        assert_eq!(item(three, "grid-column:2 / 4"), (50, 0, 100, 20));
        assert_eq!(item(three, "grid-column:b / d"), (50, 0, 100, 20));
        assert_eq!(item(three, "grid-column:c"), (100, 0, 50, 20));
        // Counted from the far end.
        assert_eq!(item(three, "grid-column:-2 / -1"), (100, 0, 50, 20));
        assert_eq!(item(three, "grid-column:1 / -1;grid-row:-2"), (0, 20, 150, 20));
        // Lines given the other way round are taken in order.
        assert_eq!(item(three, "grid-column:4 / 2"), (50, 0, 100, 20));
        // So many tracks from a line, or as far as the next line of a name, forwards and backwards.
        assert_eq!(item(three, "grid-column:2 / span 2"), (50, 0, 100, 20));
        assert_eq!(item(three, "grid-column:span 2 / 4"), (50, 0, 100, 20));
        assert_eq!(item(three, "grid-column:1 / span c"), (0, 0, 100, 20));
        assert_eq!(item(three, "grid-column:span b / 4"), (50, 0, 100, 20));
        // Of several lines of one name, the one counted.
        let same = "width:150px;grid-template-columns:[a] 50px [a] 50px [a] 50px;grid-template-rows:20px";
        assert_eq!(item(same, "grid-column:a 2 / a 3"), (50, 0, 50, 20));
        assert_eq!(item(same, "grid-column:a -1"), (100, 0, 50, 20));
        assert_eq!(item(same, "grid-column:a / span a 2"), (0, 0, 100, 20));
    }

    #[test]
    fn items_go_to_the_areas_they_name() {
        // CSS Grid 1, 7.3: named areas, and the lines they name of themselves.
        let areas = "width:150px;grid-template-columns:50px 100px;grid-template-rows:20px 30px;grid-template-areas:\"head head\" \"side main\"";
        assert_eq!(item(areas, "grid-area:main"), (50, 20, 100, 30));
        assert_eq!(item(areas, "grid-area:head"), (0, 0, 150, 20));
        assert_eq!(item(areas, "grid-column:main;grid-row:side"), (50, 20, 100, 30));
        assert_eq!(item(areas, "grid-column:side-start / main-end;grid-row:head-start / side-end"), (0, 0, 150, 50));
        assert_eq!(item(areas, "grid-area:2 / 1 / 3 / 2"), (0, 20, 50, 30));
    }

    #[test]
    fn an_item_is_put_in_its_area_as_it_asks() {
        // CSS Grid 1, 10: an item 20 square in an area 100 square.
        let one = "width:100px;grid-template-columns:100px;grid-template-rows:100px";
        let at = |style: &str| { let b = item(one, &format!("width:20px;height:20px;{style}")); (b.0, b.1) };
        assert_eq!(at(""), (0, 0));
        assert_eq!((at("justify-self:center"), at("justify-self:end"), at("align-self:center"), at("align-self:end")), ((40, 0), (80, 0), (0, 40), (0, 80)));
        assert_eq!(at("place-self:center"), (40, 40));
        // Margins that are auto take the room before any alignment does.
        assert_eq!((at("margin:auto"), at("margin-left:auto"), at("margin-top:auto"), at("margin-top:auto;align-self:center;margin-right:auto;justify-self:end")), ((40, 40), (80, 0), (0, 80), (0, 80)));
        // What the grid says for all its items, each may say otherwise.
        assert_eq!(item(&format!("{one};align-items:end;justify-items:center"), "width:20px;height:20px"), (40, 80, 20, 20));
        assert_eq!(item(&format!("{one};align-items:end;justify-items:center"), "width:20px;height:20px;align-self:start;justify-self:start"), (0, 0, 20, 20));
        // Left to itself an item fills its area.
        assert_eq!(item(one, ""), (0, 0, 100, 100));
    }

    #[test]
    fn tracks_are_as_wide_as_their_limits_allow() {
        // CSS Grid 1, 7.2 and 11: how wide the first of two columns is, in a grid 300 wide.
        let first = |columns: &str, inner: &str| shot(&format!("<div style='display:grid;width:300px;grid-template-columns:{columns}'><div style='background:#f00;height:10px;font-size:0'>{inner}</div><div style='height:10px'></div></div>")).bounds(RED).unwrap().2;
        // So many pieces 20 wide, that may be broken between any two.
        let pieces = |n: usize| "<span style='display:inline-block;width:20px;height:1px'></span>".repeat(n);
        assert_eq!(first("minmax(50px, 100px) 1fr", ""), 100);
        assert_eq!(first("minmax(50px, 30%) 1fr", ""), 90);
        assert_eq!(first("minmax(50px, 100px) 250px", ""), 50);
        assert_eq!(first("minmax(50px, 100px) 220px", ""), 80);
        assert_eq!(first("30% 1fr", ""), 90);
        // No wider than what is in it would like, up to the limit given; and no narrower than it must be.
        assert_eq!(first("fit-content(100px) 1fr", &pieces(2)), 40);
        assert_eq!(first("fit-content(100px) 1fr", &pieces(10)), 100);
        assert_eq!(first("fit-content(50%) 1fr", &pieces(10)), 150);
        assert_eq!(first("fit-content(10px) 1fr", &pieces(10)), 20);
        assert_eq!(first("min-content 1fr", &pieces(4)), 20);
        assert_eq!(first("max-content 1fr", &pieces(4)), 80);
        // What is left over is shared out by the fractions.
        assert_eq!(first("1fr 2fr", ""), 100);
        assert_eq!(first("2fr 100px", ""), 200);
        // Columns that are auto share what the fixed ones leave.
        assert_eq!(first("auto 100px", ""), 200);
        assert_eq!(first("auto auto", ""), 150);
    }
}
