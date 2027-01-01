//! Grid layout (CSS Grid Layout 2): placing items on lines and areas, sizing the tracks between
//! them, and putting each item in its area.
//!
//! Places along a row are counted from where the container starts to write. Only at the end is
//! that turned into left and right.

use super::flex::{baselines, distribute, Measured};
use super::*;
use crate::gridcss::{Areas, Bound, GridLine, Template, Track, MOST_LINES};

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
    /// Where each track starts, once the tracks have sizes.
    starts: Vec<f32>,
    lines: Lines,
    /// Tracks before the first line of the template.
    before: usize,
    /// How often an automatic repetition is repeated.
    repeats: usize,
    /// For a row: how far below its top the first baseline is that items share, and how far above
    /// its bottom the last one is.
    level: [Vec<f32>; 2],
    /// The tracks are those of the grid around this one.
    lent: bool,
}

/// A grid whose items have their places.
struct Plan {
    cells: Vec<Cell>,
    axes: [Axis; 2],
}

/// What a grid lends a subgrid of its tracks, in one direction.
#[derive(Clone)]
struct Lent {
    count: usize,
    names: Vec<(Rc<str>, i32)>,
    areas: Vec<(Rc<str>, i32, i32)>,
    gap: f32,
    /// Once they are known: where each track starts in the subgrid's content box, and its size.
    tracks: Option<Vec<(f32, f32)>>,
    level: [Vec<f32>; 2],
}

/// The columns and rows that a box about to be laid out has from the grid it is in.
pub(super) struct Lease {
    axes: [Option<Lent>; 2],
    /// Tells one lease from another: by the lines only, and by the sizes too.
    pub(super) mark: [u64; 2],
}

/// How much room there is for tracks.
#[derive(Clone, Copy, PartialEq)]
enum Room {
    /// As little as will do, to find the smallest size.
    Least,
    /// As much as they want, within the limits of the container.
    Most(f32, f32),
    Px(f32),
}

/// What an item asks of the tracks it covers, margins and all.
#[derive(Clone, Copy)]
struct Ask {
    at: usize,
    span: usize,
    /// The size it can be squeezed to by an `auto` track, if its content does not come into it.
    least: f32,
    /// Its least size comes from its content, where the tracks allow that (6.6).
    content: bool,
    min: f32,
    max: f32,
    /// The first baseline (0) it shares with others, from its top, or the last (1), from its bottom.
    line: Option<(usize, f32)>,
}

/// A part of the tracks of a grid, as a subgrid sees it.
#[derive(Clone, Copy)]
struct Window {
    from: usize,
    count: usize,
    /// The subgrid runs the other way.
    flip: bool,
    /// What goes around its content at the start and at the end.
    edge: [f32; 2],
    /// The gap of the grid whose tracks they are.
    gap: f32,
}

impl Window {
    fn all(axis: &Axis) -> Window {
        Window { from: 0, count: axis.tracks.len(), flip: false, edge: [0.0; 2], gap: axis.gap }
    }
    /// Where some of the subgrid's tracks are among those of the grid, and what is to be added to
    /// an item in them, before and after it: a subgrid whose gaps are wider has less room (9).
    fn of(&self, at: usize, span: usize, gap: f32) -> (usize, [f32; 2]) {
        let at = if self.flip { self.count - at - span } else { at };
        let more = (gap - self.gap) / 2.0;
        (self.from + at, [if at == 0 { self.edge[0] } else { more }, if at + span >= self.count { self.edge[1] } else { more }])
    }
    /// The same for a subgrid in this one.
    fn inner(&self, at: usize, span: usize, gap: f32, flip: bool, edge: [f32; 2]) -> Window {
        let (from, more) = self.of(at, span, gap);
        Window { from, count: span, flip: self.flip != flip, edge: [more[0] + edge[0], more[1] + edge[1]], gap: self.gap }
    }
}

/// How the columns and the rows of a grid container came out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tracks {
    /// Where each track starts in the content box, from the side the container writes from, and its size.
    pub at: [Vec<(f32, f32)>; 2],
    /// Tracks before the first line of the template.
    pub before: [usize; 2],
    /// How often an automatic repetition is repeated.
    pub repeats: [usize; 2],
    pub lent: [bool; 2],
}

/// The lines of a grid that boxes placed absolutely are held to.
pub(super) struct Held {
    axes: [Axis; 2],
    pub(super) rtl: bool,
}

impl Held {
    /// The area between the lines that such a box names (9), from left to right and from top to
    /// bottom in the grid's padding box. That box ends it where no line is named, or none there is.
    pub(super) fn area(&self, g: &[GridLine; 4], padding: &[f32; 4], size: [f32; 2]) -> [(f32, f32); 2] {
        [0, 1].map(|a| {
            let axis = &self.axes[a];
            let (from, to) = axis.lines.ends(&g[a * 2], &g[a * 2 + 1]);
            let flip = a == 0 && self.rtl;
            let before = padding[if a == 1 { 0 } else if flip { 1 } else { 3 }];
            let from = line_at(axis, from, false).map_or(0.0, |v| before + v);
            let to = line_at(axis, to, true).map_or(size[a], |v| before + v).max(from);
            if flip { (size[0] - to, size[0] - from) } else { (from, to) }
        })
    }
}

/// Where the columns and the rows of a grid container begin and end, in the document: for the developer tools.
pub fn shown_tracks(b: &LBox) -> Option<[Vec<(f32, f32)>; 2]> {
    let t = b.tracks.as_ref()?;
    let cols = t.at[0].iter().map(|&(x, w)| if b.style.rtl { (b.x + b.w - x - w, b.x + b.w - x) } else { (b.x + x, b.x + x + w) });
    Some([cols.collect(), t.at[1].iter().map(|&(y, h)| (b.y + y, b.y + y + h)).collect()])
}

/// Share out room equally among things that can take only so much. Returns what is left.
fn level_out(mut extra: f32, room: &[f32], out: &mut [f32]) -> f32 {
    if room.iter().all(|r| *r == f32::INFINITY) {
        let each = extra / room.len().max(1) as f32;
        out.iter_mut().for_each(|o| *o += each);
        return if room.is_empty() { extra } else { 0.0 };
    }
    let mut order: Vec<usize> = (0..room.len()).collect();
    order.sort_by(|&a, &b| room[a].total_cmp(&room[b]));
    for (i, &k) in order.iter().enumerate() {
        let give = (extra / (order.len() - i) as f32).min(room[k].max(0.0));
        out[k] += give;
        extra -= give;
    }
    extra
}

/// The baselines of a track that nothing is aligned to.
const NO_LINE: f32 = f32::NEG_INFINITY;

impl Axis {
    fn gaps(&self, at: usize, span: usize) -> f32 {
        let n = if self.gone.is_empty() { span } else { (at..at + span).filter(|&k| !self.gone[k]).count() };
        self.gap * (n as f32 - 1.0).max(0.0)
    }
    fn is_gone(&self, k: usize) -> bool {
        self.gone.get(k).is_some_and(|g| *g)
    }
    /// The room from one track to another, all that is between them included.
    fn area(&self, at: usize, span: usize) -> f32 {
        let last = at + span - 1;
        (self.starts[last] + self.sizes[last] - self.starts[at]).max(0.0)
    }
    fn total(&self) -> f32 {
        self.sizes.iter().sum::<f32>() + self.gaps(0, self.sizes.len())
    }
    /// The size of some tracks that is certain before anything is known of what is in them.
    fn certain(&self, at: usize, span: usize, room: Option<f32>) -> Option<f32> {
        if !self.starts.is_empty() {
            return Some(self.area(at, span));
        }
        if self.lent {
            return room.filter(|_| span == self.tracks.len());
        }
        let mut sum = self.gaps(at, span);
        for t in &self.tracks[at..at + span] {
            match (t.min, t.max) {
                (Bound::Len(a), Bound::Len(b)) if a == b => sum += a.known(room)?.max(0.0),
                _ => return None,
            }
        }
        Some(sum)
    }

    /// Put the tracks in their places, with spare room spread as the container's alignment says.
    fn set_out(&mut self, spare: f32, how: Justify, safe: bool, rtl: bool) {
        if self.lent {
            return;
        }
        let n = (0..self.sizes.len()).filter(|&k| !self.is_gone(k)).count();
        let (mut at, between) = distribute(how, safe, spare, n, false, if rtl { spare } else { 0.0 });
        self.starts.clear();
        for k in 0..self.sizes.len() {
            self.starts.push(at);
            if !self.is_gone(k) {
                at += self.sizes[k] + self.gap + between;
            }
        }
    }

    /// 12.3 to 12.8: size the tracks for what the items ask.
    fn size(&mut self, asks: &[Ask], room: Room, stretch: bool) {
        if self.lent {
            return;
        }
        let n = self.tracks.len();
        let whole = if let Room::Px(v) = room { Some(v) } else { None };
        // A share of an unknown size is as good as `auto`.
        let known = |b: Bound<Size>| match b {
            Bound::Len(s) => s.known(whole).map_or(Bound::Auto, |v| Bound::Len(v.max(0.0))),
            Bound::Fit(s) => s.known(whole).map_or(Bound::Max, |v| Bound::Fit(v.max(0.0))),
            Bound::Fr(f) => Bound::Fr(f),
            Bound::Auto => Bound::Auto,
            Bound::Min => Bound::Min,
            Bound::Max => Bound::Max,
        };
        let min: Vec<Bound<f32>> = self.tracks.iter().enumerate().map(|(k, t)| if self.is_gone(k) { Bound::Len(0.0) } else { known(t.min) }).collect();
        let max: Vec<Bound<f32>> = self.tracks.iter().enumerate().map(|(k, t)| if self.is_gone(k) { Bound::Len(0.0) } else { known(t.max) }).collect();
        let factor = |k: usize| if let Bound::Fr(f) = max[k] { Some(f) } else { None };
        let mut base: Vec<f32> = min.iter().map(|b| if let Bound::Len(v) = b { *v } else { 0.0 }).collect();
        let mut limit: Vec<f32> = max.iter().zip(&base).map(|(b, base)| match b {
            Bound::Len(v) => v.max(*base),
            Bound::Fr(_) => *base,
            _ => f32::INFINITY,
        }).collect();
        let any_flex = max.iter().any(|b| matches!(b, Bound::Fr(_)));
        let gaps = |a: &Ask| self.gaps(a.at, a.span);
        let flex = |a: &Ask| any_flex && (a.at..a.at + a.span).any(|k| factor(k).is_some());
        // The most that tracks with a limit of their own hold, if all have one.
        let most = |a: &Ask| -> f32 {
            let sum: f32 = (a.at..a.at + a.span).map(|k| if let Bound::Len(m) = max[k] { m } else { f32::INFINITY }).sum();
            sum + gaps(a)
        };
        // 6.6: what an item can be squeezed to.
        let least = |a: &Ask| -> f32 {
            let auto = a.content && (a.at..a.at + a.span).any(|k| matches!(min[k], Bound::Auto)) && !(a.span > 1 && flex(a));
            if auto { a.least.max(a.min.min(most(a))) } else { a.least }
        };
        // The same for a size that `fit-content()` holds back too (12.5).
        let limited = |a: &Ask, size: f32| -> f32 {
            let sum: f32 = (a.at..a.at + a.span).map(|k| if let Bound::Len(m) | Bound::Fit(m) = max[k] { m } else { f32::INFINITY }).sum();
            size.min(sum + gaps(a)).max(least(a))
        };
        let squeezed = |a: &Ask| if room == Room::Least { limited(a, a.min) } else { least(a) };
        let wide_open = matches!(room, Room::Most(..));

        // Items by how many tracks they cover, those over flexible tracks last and all at once.
        let mut order: Vec<(bool, usize, usize)> = asks.iter().enumerate().map(|(i, a)| (flex(a), a.span, i)).collect();
        if asks.iter().any(|a| a.span > 1) {
            order.sort_unstable();
        }
        let mut from = 0;
        while from < order.len() {
            let (over_flex, span) = (order[from].0, order[from].1);
            let to = order[from..].iter().position(|o| o.0 != over_flex || (!over_flex && o.1 != span)).map_or(order.len(), |p| from + p);
            let group: Vec<&Ask> = order[from..to].iter().map(|o| &asks[o.2]).collect();
            from = to;
            if !over_flex && span == 1 {
                for a in group {
                    let k = a.at;
                    let size = match min[k] {
                        Bound::Len(_) => 0.0,
                        Bound::Min => a.min,
                        Bound::Max => a.max,
                        _ if wide_open => limited(a, a.max),
                        _ => squeezed(a),
                    };
                    base[k] = base[k].max(size);
                    let wish = match max[k] {
                        Bound::Min => a.min,
                        Bound::Auto | Bound::Max | Bound::Fit(_) => a.max,
                        _ => continue,
                    };
                    limit[k] = if limit[k].is_finite() { limit[k].max(wish) } else { wish };
                }
                for k in 0..n {
                    if let (Bound::Fit(m), true) = (max[k], limit[k].is_finite()) {
                        limit[k] = limit[k].min(m);
                    }
                    limit[k] = limit[k].max(base[k]);
                }
                continue;
            }
            // 12.5.1: make room for items in the base sizes of the tracks that `open` picks, as far
            // as `beyond` or else all of them once they are at their limits.
            let grow = |base: &mut Vec<f32>, limit: &mut Vec<f32>, open: &dyn Fn(usize) -> bool, beyond: &dyn Fn(usize) -> bool, want: &dyn Fn(&Ask) -> f32| {
                let mut more: Vec<f32> = Vec::new();
                let (mut held, mut extras) = (Vec::new(), Vec::new());
                for a in &group {
                    let over = a.at..a.at + a.span;
                    held.clear();
                    held.extend(over.clone().filter(|&k| open(k) && !self.is_gone(k) && (!over_flex || factor(k).is_some())));
                    if held.is_empty() {
                        continue;
                    }
                    let extra = want(a) - gaps(a) - base[over].iter().sum::<f32>();
                    if extra <= 0.0 {
                        continue;
                    }
                    extras.clear();
                    extras.resize(held.len(), 0.0);
                    if over_flex {
                        // Flexible tracks share it by their factors.
                        let sum: f32 = held.iter().filter_map(|&k| factor(k)).sum();
                        for (e, &k) in extras.iter_mut().zip(&held) {
                            *e = if sum > 0.0 { extra * factor(k).unwrap_or(0.0) / sum } else { extra / held.len() as f32 };
                        }
                    } else {
                        let rooms: Vec<f32> = held.iter().map(|&k| limit[k] - base[k]).collect();
                        let left = level_out(extra, &rooms, &mut extras);
                        if left > 0.0 {
                            let n = held.iter().filter(|&&k| beyond(k)).count();
                            for (e, _) in extras.iter_mut().zip(&held).filter(|&(_, &k)| n == 0 || beyond(k)) {
                                *e += left / if n == 0 { held.len() } else { n } as f32;
                            }
                        }
                    }
                    more.resize(n, 0.0);
                    held.iter().zip(&extras).for_each(|(&k, e)| more[k] = more[k].max(*e));
                }
                for (k, m) in more.iter().enumerate() {
                    base[k] += m;
                    limit[k] = limit[k].max(base[k]);
                }
            };
            let by_content = |k: usize| matches!(max[k], Bound::Auto | Bound::Min | Bound::Max | Bound::Fit(_));
            let by_most = |k: usize| matches!(max[k], Bound::Auto | Bound::Max | Bound::Fit(_));
            grow(&mut base, &mut limit, &|k| !matches!(min[k], Bound::Len(_)), &by_content, &squeezed);
            grow(&mut base, &mut limit, &|k| matches!(min[k], Bound::Min | Bound::Max), &by_content, &|a| a.min);
            if wide_open {
                grow(&mut base, &mut limit, &|k| matches!(min[k], Bound::Auto | Bound::Max), &by_most, &|a| limited(a, a.max));
            }
            grow(&mut base, &mut limit, &|k| matches!(min[k], Bound::Max), &by_most, &|a| a.max);
            if over_flex {
                continue;
            }
            // The limits of tracks that have none but their content, likewise.
            let mut free: Vec<bool> = Vec::new();
            for (least, open) in [(true, &by_content as &dyn Fn(usize) -> bool), (false, &by_most)] {
                let mut more: Vec<f32> = Vec::new();
                for a in &group {
                    let over = a.at..a.at + a.span;
                    let held: Vec<usize> = over.clone().filter(|&k| open(k) && !self.is_gone(k)).collect();
                    if held.is_empty() {
                        continue;
                    }
                    more.resize(n, -1.0);
                    let now = |k: usize| if limit[k].is_finite() { limit[k] } else { base[k] };
                    let extra = (if least { a.min } else { a.max } - gaps(a) - over.map(now).sum::<f32>()).max(0.0);
                    let top = |k: usize| if let Bound::Fit(m) = max[k] { (m - now(k)).max(0.0) } else { f32::INFINITY };
                    let rooms: Vec<f32> = held.iter().map(|&k| if limit[k].is_infinite() || free.get(k) == Some(&true) { top(k) } else { 0.0 }).collect();
                    let mut extras = vec![0.0; held.len()];
                    let left = level_out(extra, &rooms, &mut extras);
                    if left > 0.0 {
                        let rooms: Vec<f32> = held.iter().zip(&extras).map(|(&k, e)| top(k) - e).collect();
                        level_out(left, &rooms, &mut extras);
                    }
                    held.iter().zip(&extras).for_each(|(&k, e)| more[k] = more[k].max(*e));
                }
                // A limit found just now may be raised without regard to it in the next step.
                free = limit.iter().zip(&more).map(|(l, m)| least && l.is_infinite() && *m >= 0.0).collect();
                for (k, m) in more.iter().enumerate().filter(|(_, m)| **m >= 0.0) {
                    limit[k] = if limit[k].is_finite() { limit[k] } else { base[k] } + m;
                }
            }
        }
        for k in 0..n {
            if limit[k].is_infinite() {
                limit[k] = base[k];
            }
        }

        // 12.6: grow towards the limits with the room that is left.
        let gaps_all = self.gaps(0, n);
        let used = |base: &[f32]| gaps_all + base.iter().sum::<f32>();
        let fill = |base: &mut Vec<f32>, w: f32| {
            let rooms: Vec<f32> = limit.iter().zip(base.iter()).map(|(l, b)| l - b).collect();
            let extra = w - used(base);
            if extra > 0.0 {
                level_out(extra, &rooms, base);
            }
        };
        match room {
            Room::Px(w) => fill(&mut base, w),
            Room::Most(_, top) if used(&limit) > top => fill(&mut base, top),
            Room::Most(..) => base = limit,
            Room::Least => {}
        }
        // 12.7: flexible tracks share the rest.
        if any_flex {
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
            let grown = |fr: f32| -> Vec<f32> { (0..n).map(|k| factor(k).map_or(base[k], |f| base[k].max(f * fr))).collect() };
            base = match room {
                Room::Px(w) => grown(share(0, n, w, &base)),
                Room::Least => base,
                Room::Most(low, top) => {
                    let own = (0..n).filter_map(|k| factor(k).map(|f| base[k] / f.max(1.0))).fold(0.0, f32::max);
                    let fr = asks.iter().filter(|a| flex(a)).map(|a| share(a.at, a.span, a.max, &base)).fold(own, f32::max);
                    let out = grown(fr);
                    match used(&out) {
                        w if w < low => grown(share(0, n, low, &base)),
                        w if w > top => grown(share(0, n, top, &base)),
                        _ => out,
                    }
                }
            };
        }
        // 12.8: what nobody asked for goes to the tracks sized by content.
        let whole = match room {
            Room::Px(w) => w,
            Room::Most(low, _) => low,
            Room::Least => 0.0,
        };
        let extra = whole - used(&base);
        if stretch && extra > 0.0 {
            let autos: Vec<usize> = (0..n).filter(|&k| matches!(max[k], Bound::Auto)).collect();
            autos.iter().for_each(|&k| base[k] += extra / autos.len() as f32);
        }
        self.sizes = base;
    }
}

/// The lines a template has, with their names.
#[derive(Clone, Default)]
struct Lines {
    count: i32,
    names: Vec<(Rc<str>, i32)>,
    /// Named areas with their first and last line.
    areas: Vec<(Rc<str>, i32, i32)>,
}

impl Lines {
    /// The so-manieth line of a name, counting lines past the template as having every name.
    fn named(&self, name: &str, nth: i32) -> i32 {
        let mut found: Vec<i32> = self.called(name).collect();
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
                let edge = if end { "-end" } else { "-start" };
                let area = self.areas.iter().filter(|a| a.0 == *name).map(|a| if end { a.2 } else { a.1 });
                let written = self.names.iter().filter(|n| n.0.strip_suffix(edge) == Some(&**name)).map(|n| n.1);
                Some(area.chain(written).min().unwrap_or_else(|| self.named(name, 1)))
            }
            _ => None,
        }
    }

    /// Where an item asks to go: its first track, if it says, and how many it covers, if it says.
    fn place(&self, start: &GridLine, end: &GridLine) -> (Option<i32>, Option<i32>) {
        let (at, span) = match (self.line(start, false), self.line(end, true)) {
            (Some(a), Some(z)) => (Some(a.min(z)), Some((a - z).abs().max(1))),
            (Some(a), None) => {
                let n = match end {
                    GridLine::Span(n) => Some(*n),
                    GridLine::Until(name, n) => {
                        let mut after: Vec<i32> = self.called(name).filter(|x| *x > a).collect();
                        after.sort_unstable();
                        after.dedup();
                        Some(after.get(*n as usize - 1).map_or(self.count.max(a) + n - after.len() as i32 - a, |z| z - a))
                    }
                    _ => None,
                };
                (Some(a), n)
            }
            (None, Some(z)) => {
                let n = match start {
                    GridLine::Span(n) => Some(*n),
                    GridLine::Until(name, n) => {
                        let mut before: Vec<i32> = self.called(name).filter(|x| *x < z).collect();
                        before.sort_unstable();
                        before.dedup();
                        let at = before.len() as i32 - n;
                        Some(if at >= 0 { z - before[at as usize] } else { z - (z.min(0) + at) })
                    }
                    _ => None,
                };
                (Some(z), n)
            }
            (None, None) => match (start, end) {
                (GridLine::Span(n), _) | (GridLine::Auto, GridLine::Span(n)) => (None, Some(*n)),
                (GridLine::Until(..), _) | (_, GridLine::Until(..)) => (None, Some(1)),
                _ => (None, None),
            },
        };
        let span = span.map(|n| n.clamp(1, MOST_LINES));
        // From the last line it is counted back.
        let back = self.line(start, false).is_none() && at.is_some();
        (at.map(|a| (a - if back { span.unwrap_or(1) } else { 0 }).clamp(-MOST_LINES, MOST_LINES)), span)
    }

    /// The lines that an absolutely positioned child is held to (9).
    fn ends(&self, start: &GridLine, end: &GridLine) -> (Option<i32>, Option<i32>) {
        let (a, z) = (self.line(start, false), self.line(end, true));
        match (a, z) {
            (Some(a), Some(z)) if a == z => (Some(a), Some(a + 1)),
            (Some(a), Some(z)) => (Some(a.min(z)), Some(a.max(z))),
            _ => match self.place(start, end) {
                (Some(at), Some(n)) => (Some(at), Some(at + n)),
                _ => (a, z),
            },
        }
    }

    /// The lines of a name.
    fn called<'a>(&'a self, name: &'a str) -> impl Iterator<Item = i32> + 'a {
        let areas = self.areas.iter().flat_map(move |a| [("-start", a.1), ("-end", a.2)].into_iter().filter(move |e| name.strip_suffix(e.0) == Some(&*a.0)).map(|e| e.1));
        self.names.iter().filter(move |x| &*x.0 == name).map(|x| x.1).chain(areas)
    }
}

/// The cells that are taken. Of each line of them, along the direction items flow in, the
/// stretches of it that are, in order.
struct Taken {
    across: usize,
    rows: Vec<Vec<(usize, usize)>>,
}

impl Taken {
    /// The first place for something so large in these rows, from a cell on.
    fn free(&self, row: usize, from: usize, rows: usize, cols: usize) -> usize {
        let mut at = from;
        'again: loop {
            for r in self.rows.iter().skip(row).take(rows) {
                let i = r.partition_point(|s| s.1 <= at);
                if r.get(i).is_some_and(|s| s.0 < at + cols) {
                    at = r[i].1;
                    continue 'again;
                }
            }
            return at;
        }
    }
    fn take(&mut self, row: usize, col: usize, rows: usize, cols: usize) {
        if self.rows.len() < row + rows {
            self.rows.resize(row + rows, Vec::new());
        }
        for r in &mut self.rows[row..row + rows] {
            let (a, z) = (r.partition_point(|s| s.1 < col), r.partition_point(|s| s.0 <= col + cols));
            let new = if a < z { (r[a].0.min(col), r[z - 1].1.max(col + cols)) } else { (col, col + cols) };
            r.splice(a..z, [new]);
        }
    }
}

/// How often `repeat(auto-fill)` goes into the room there is (7.2.3.2): as often as fits, and if only
/// the least room is known, as often as it takes to fill that.
fn repeats(t: &Template<Size>, room: Option<f32>, least: Option<f32>, gap: f32) -> usize {
    let Some(r) = &t.repeat else { return 0 };
    let base = room.or(least);
    let fixed = |t: &T| {
        let of = |b: &Bound<Size>| if let Bound::Len(s) = b { s.known(base) } else { None };
        match (of(&t.max), of(&t.min)) {
            (Some(a), b) => a.max(b.unwrap_or(0.0)),
            (None, b) => b.unwrap_or(0.0),
        }
    };
    let rest: f32 = t.tracks.iter().map(|t| fixed(t) + gap).sum::<f32>() - gap;
    let each: f32 = r.tracks.iter().map(|t| fixed(t).max(1.0) + gap).sum();
    let count = match (room, least) {
        (Some(w), _) => ((w - rest) / each + 0.0001).floor(),
        (None, Some(w)) => ((w - rest) / each - 0.0001).ceil(),
        _ => 1.0,
    };
    (count.max(1.0) as usize).min((MOST_LINES as usize / r.tracks.len().max(1)).max(1))
}

fn hash_of(l: &Option<Lent>, h: &mut impl std::hash::Hasher, sizes: bool) {
    use std::hash::Hash;
    let Some(l) = l else { return h.write_u8(0) };
    l.count.hash(h);
    if sizes {
        for (a, w) in l.tracks.iter().flatten() {
            (a.to_bits(), w.to_bits()).hash(h);
        }
        l.level.iter().flatten().for_each(|v| v.to_bits().hash(h));
    } else {
        (&l.names, &l.areas).hash(h);
    }
}

/// Is a child of a grid one that takes its columns (0) or rows (1) from it?
fn is_sub(c: &LBox, a: usize) -> bool {
    c.is_grid() && !c.style.is_abs() && c.style.container_type == 0 && if a == 0 { c.style.grid_columns.subgrid } else { c.style.grid_rows.subgrid }
}

/// Does an item fill its area if it can? Pictures and the like do so only if told to, but the
/// controls of a form as any other box.
fn fills(c: &LBox, how: Align) -> bool {
    match c.kind {
        Kind::Replaced(Replaced::Color(_)) => false,
        Kind::Replaced(Replaced::Checkbox(_) | Replaced::Radio(_) | Replaced::Range(..)) => matches!(how, Align::Stretch | Align::Normal),
        Kind::Replaced(_) => how == Align::Stretch,
        _ => matches!(how, Align::Stretch | Align::Normal),
    }
}

/// Whatever is in a subgrid, its first and its last track hold its margins, borders and paddings (9).
fn edge_asks(at: usize, span: usize, edge: [f32; 2], out: &mut Vec<Ask>) {
    let ask = |at: usize, size: f32| Ask { at, span: 1, least: size, content: false, min: size, max: size, line: None };
    if span == 1 {
        return out.push(ask(at, (edge[0] + edge[1]).max(0.0)));
    }
    out.push(ask(at, edge[0].max(0.0)));
    out.push(ask(at + span - 1, edge[1].max(0.0)));
}

/// Room that the margins, borders and paddings of a subgrid take at the start and the end of an axis,
/// as the grid around it runs.
fn edges(s: &Style, a: usize, rtl: bool, cw: f32) -> [f32; 2] {
    let side = |i: usize| s.margin[i].or0(cw) + s.bw(i) + s.padding[i].or0(cw);
    match (a, rtl) {
        (1, _) => [side(0), side(2)],
        (_, false) => [side(3), side(1)],
        _ => [side(1), side(3)],
    }
}

/// How an item is put along a row and in the other direction, and whether only as far as it does not stick out.
pub(super) fn wishes(st: &Style, s: &Style) -> [(Align, bool); 2] {
    let pick = |own: (Align, u8), all: (Align, u8)| if own.0 == Align::Auto { (all.0, all.1 == 1) } else { (own.0, own.1 == 1) };
    [pick((s.justify_self, s.safety[5]), (st.justify_items, st.safety[4])), pick((s.align_self, s.safety[2]), (st.align_items, st.safety[1]))]
}

/// How much of the spare room goes before an item: counted from where its container starts to
/// write (`rtl`), which may not be where it does itself.
pub(super) fn lead(how: Align, a: usize, rtl: bool, own_rtl: bool) -> f32 {
    let turned = a == 0 && rtl != own_rtl;
    match how {
        Align::Center => 0.5,
        Align::End | Align::FlexEnd | Align::LastBaseline => 1.0,
        Align::SelfStart if turned => 1.0,
        Align::SelfEnd if !turned => 1.0,
        Align::Left if a == 0 && rtl => 1.0,
        Align::Right if a == 0 && !rtl => 1.0,
        _ => 0.0,
    }
}

/// A line of a grid that an absolutely positioned child is held to, if there is one: where the
/// track after it starts, or where the one before it ends.
fn line_at(axis: &Axis, line: Option<i32>, end: bool) -> Option<f32> {
    let n = axis.sizes.len() as i32;
    let k = line? + axis.before as i32;
    if k < 0 || k > n {
        return None;
    }
    // Tracks that take no room are as good as not there.
    let k = k as usize;
    let before = (0..k).rev().find(|&j| !axis.is_gone(j)).map(|j| axis.starts[j] + axis.sizes[j]);
    let after = (k..axis.sizes.len()).find(|&j| !axis.is_gone(j)).map(|j| axis.starts[j]);
    Some(if end { before.or(after) } else { after.or(before) }.unwrap_or(0.0))
}

impl Lay<'_> {
    /// Put the items of a grid on its tracks (8). `room` is the content box, as far as it is known,
    /// and `least` how small it may be at least.
    fn grid_place(&self, st: &Style, children: &[LBox], room: [Option<f32>; 2], least: [Option<f32>; 2], lease: Option<&Lease>) -> Plan {
        let mut order: Vec<usize> = (0..children.len()).filter(|&i| !children[i].style.is_abs()).collect();
        order.sort_by_key(|&i| children[i].style.order);
        let templates = [&st.grid_columns, &st.grid_rows];
        let lent = [0, 1].map(|a| lease.and_then(|l| l.axes[a].as_ref()));
        // A subgrid that says nothing of its gaps has those of the grid around it (9).
        let gaps = [0, 1].map(|a| match (if a == 0 { st.gap.1 } else { st.gap.0 }, lent[a]) {
            (Size::Auto, Some(l)) => l.gap,
            (g, _) => g.or0(room[a].unwrap_or(0.0)),
        });
        let areas: Option<&Areas> = st.grid_areas.as_deref();
        let plain = [Track { min: Bound::Auto, max: Bound::Auto }];
        let mut lists: Vec<(Vec<T>, Lines, usize)> = Vec::new();
        for (a, t) in templates.into_iter().enumerate() {
            let own = |lines: &mut Lines| {
                for (n, b) in areas.iter().flat_map(|r| &r.list) {
                    lines.areas.push((n.clone(), (b[a * 2] as i32).min(lines.count), (b[a * 2 + 1] as i32).min(lines.count)));
                }
            };
            if let Some(l) = lent[a] {
                let n = t.line_repeats(l.count);
                let mut lines = Lines { count: l.count as i32, names: t.names_for(n), areas: Vec::new() };
                lines.names.retain(|n| n.1 <= lines.count);
                own(&mut lines);
                lines.names.extend(l.names.iter().cloned());
                lines.areas.extend(l.areas.iter().cloned());
                lists.push((vec![plain[0]; l.count], lines, n));
                continue;
            }
            let n = if t.subgrid { 0 } else { repeats(t, room[a], least[a], gaps[a]) };
            let mut tracks = if t.subgrid { Vec::new() } else { t.tracks.clone() };
            if let Some(r) = t.repeat.as_ref().filter(|_| n > 0) {
                tracks.splice(r.at..r.at, std::iter::repeat_n(&r.tracks, n).flatten().copied());
            }
            let most = areas.map_or(0, |r| if a == 0 { r.cols } else { r.rows });
            let mut lines = Lines { count: tracks.len().max(most) as i32, names: if t.subgrid { Vec::new() } else { t.names_for(n) }, areas: Vec::new() };
            own(&mut lines);
            lists.push((tracks, lines, n));
        }
        // Each item's wishes as [columns, rows].
        let mut wants: Vec<[(Option<i32>, i32); 2]> = order
            .iter()
            .map(|&i| {
                let c = &children[i];
                let g = &c.style.grid_place;
                [0, 1].map(|a| {
                    let (at, span) = lists[a].1.place(&g[a * 2], &g[a * 2 + 1]);
                    // A subgrid covers as many tracks as it has names for the lines of.
                    let span = span.unwrap_or_else(|| if is_sub(c, a) { [&c.style.grid_columns, &c.style.grid_rows][a].lines_named().saturating_sub(1).max(1) as i32 } else { 1 });
                    match lent[a] {
                        None => (at, span),
                        // There are no tracks but those that are lent.
                        Some(l) => {
                            let n = l.count as i32;
                            let from = at.map(|at| at.clamp(0, n - 1));
                            let to = at.map(|at| (at + span).clamp(1, n));
                            (from, from.zip(to).map_or(span.min(n), |(a, z)| (z - a).max(1)))
                        }
                    }
                })
            })
            .collect();
        // Lines before the first of the template move everything along.
        let before = [0, 1].map(|a| wants.iter().filter_map(|w| w[a].0).min().unwrap_or(0).min(0).unsigned_abs() as usize);
        wants.iter_mut().for_each(|w| w.iter_mut().zip(before).for_each(|(w, b)| w.0 = w.0.map(|v| v + b as i32)));
        // Items flow along `along`, a line of `across` at a time.
        let (across, along) = if st.grid_flow.0 { (1, 0) } else { (0, 1) };
        let most = wants.iter().map(|w| w[across].0.unwrap_or(0) + w[across].1).max().unwrap_or(1).max(1) as usize;
        let mut taken = Taken { across: most.max(lists[across].1.count as usize + before[across]), rows: Vec::new() };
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
            let mut c = taken.free(r, start, rows, cols);
            if c + cols > taken.across {
                if lent[across].is_some() {
                    c = taken.across.saturating_sub(cols);
                } else {
                    taken.across = c + cols;
                }
            }
            taken.take(r, c, rows, cols);
            from.insert(r, c + cols);
            *spot = Some((r, c));
        }
        let (mut row, mut col) = (0, 0);
        // Packed tightly, each starts at the top again; but what is as large as another finds no room before that one.
        let mut last: HashMap<(usize, usize, Option<i32>), (usize, usize)> = HashMap::default();
        for (w, spot) in wants.iter().zip(&mut spots) {
            if spot.is_some() {
                continue;
            }
            let (rows, cols) = size(w);
            let key = (rows, cols, w[across].0);
            if dense {
                (row, col) = last.get(&key).copied().unwrap_or((0, 0));
            }
            if let Some(c) = w[across].0 {
                let c = c as usize;
                if c < col {
                    row += 1;
                }
                while taken.free(row, c, rows, cols) != c {
                    row += 1;
                }
                col = c;
            } else {
                loop {
                    col = taken.free(row, col, rows, cols);
                    if col + cols <= taken.across {
                        break;
                    }
                    (row, col) = (row + 1, 0);
                }
            }
            taken.take(row, col, rows, cols);
            *spot = Some((row, col));
            last.insert(key, (row, col));
            col += cols;
        }
        let cells: Vec<Cell> = order
            .iter()
            .zip(&wants)
            .zip(&spots)
            .map(|((&i, w), s)| {
                let (r, c) = s.unwrap_or((0, 0));
                let mut at = if along == 1 { [c, r] } else { [r, c] };
                let mut span = [w[0].1 as usize, w[1].1 as usize];
                for a in 0..2 {
                    // What the flow carries past the end of lent tracks stays in the last of them.
                    if let Some(l) = lent[a] {
                        at[a] = at[a].min(l.count - 1);
                        span[a] = span[a].min(l.count - at[a]);
                    }
                }
                Cell { i, at, span }
            })
            .collect();
        let mut it = lists.into_iter().enumerate().map(|(a, (list, lines, n))| {
            if let Some(l) = lent[a] {
                let (starts, sizes) = l.tracks.iter().flatten().copied().unzip();
                return Axis { sizes, starts, tracks: list, gone: Vec::new(), gap: gaps[a], lines, before: 0, repeats: n, level: l.level.clone(), lent: true };
            }
            let need = cells.iter().map(|c| c.at[a] + c.span[a]).max().unwrap_or(0).max(before[a] + lines.count as usize);
            let auto = &st.grid_auto[a];
            let (b, count) = (before[a], list.len());
            // Tracks nobody described repeat the pattern of grid-auto-columns or -rows both ways.
            let tracks: Vec<T> = (0..need)
                .map(|k| match k {
                    k if k < b => auto[(auto.len() - 1) - (b - 1 - k) % auto.len()],
                    k if k < b + count => list[k - b],
                    k => auto[(k - b - count) % auto.len()],
                })
                .collect();
            let mut gone = Vec::new();
            if let Some(r) = templates[a].repeat.as_ref().filter(|r| r.fit && !templates[a].subgrid) {
                gone = vec![false; need];
                gone[b + r.at..b + r.at + n * r.tracks.len()].fill(true);
                for c in &cells {
                    gone[c.at[a]..c.at[a] + c.span[a]].fill(false);
                }
            }
            Axis { sizes: Vec::new(), starts: Vec::new(), tracks, gone, gap: gaps[a], lines, before: b, repeats: n, level: [Vec::new(), Vec::new()], lent: false }
        });
        let axes = [it.next().unwrap(), it.next().unwrap()];
        Plan { cells, axes }
    }

    /// Give a subgrid what it takes of the tracks around it, as far as those are known.
    fn lend(&mut self, plan: &Plan, cell: &Cell, c: &LBox, rtl: bool, cw: f32) {
        let axes = [0, 1].map(|a| {
            if !is_sub(c, a) {
                return None;
            }
            let (axis, at, count) = (&plan.axes[a], cell.at[a], cell.span[a]);
            let flip = a == 0 && c.style.rtl != rtl;
            let turn = |l: i32| if flip { count as i32 - l } else { l };
            let first = at as i32 - axis.before as i32;
            let inside = |l: i32| (0..=count as i32).contains(&(l - first));
            let mut names: Vec<(Rc<str>, i32)> = axis.lines.names.iter().filter(|n| inside(n.1)).map(|n| (n.0.clone(), turn(n.1 - first))).collect();
            names.sort_by_key(|n| n.1);
            let clip = |l: i32| (l - first).clamp(0, count as i32);
            let areas = axis.lines.areas.iter().map(|x| (x.0.clone(), clip(x.1), clip(x.2))).filter(|x| x.1 < x.2).map(|x| if flip { (x.0, turn(x.2), turn(x.1)) } else { x }).collect();
            if axis.starts.is_empty() {
                return Some(Lent { count, names, areas, gap: axis.gap, tracks: None, level: [Vec::new(), Vec::new()] });
            }
            let edge = edges(&c.style, a, rtl, cw);
            let from = axis.starts[at];
            let whole = (axis.area(at, count) - edge[0] - edge[1]).max(0.0);
            let gap = if a == 0 { c.style.gap.1 } else { c.style.gap.0 };
            // A subgrid that says nothing of its gaps has those of the grid.
            let own = if gap.is_auto() { None } else { Some(gap.or0(whole)) };
            let end = |k: usize| axis.starts[k] + axis.sizes[k];
            let mut tracks: Vec<(f32, f32)> = (at..at + count)
                .map(|k| {
                    // Half a gap on either side of the middle between two tracks.
                    let side = |a: usize, z: usize, before: bool| {
                        let (x, y) = (end(a), axis.starts[z]);
                        match own {
                            Some(g) if !axis.is_gone(a) && !axis.is_gone(z) => (x + y) / 2.0 + if before { -g / 2.0 } else { g / 2.0 },
                            _ => if before { x } else { y },
                        }
                    };
                    let a = if k == at { edge[0] } else { side(k - 1, k, false) - from };
                    let z = if k + 1 == at + count { edge[0] + whole } else { side(k, k + 1, true) - from };
                    // With very wide gaps nothing is left of a track, and less: its end comes before its start.
                    (a - edge[0], z - a)
                })
                .collect();
            let mut level = [Vec::new(), Vec::new()];
            if a == 1 && !axis.level[0].is_empty() {
                level[0] = (at..at + count).map(|k| axis.level[0][k] + axis.starts[k] - (tracks[k - at].0 + edge[0] + from)).collect();
                level[1] = (at..at + count).map(|k| axis.level[1][k] - (end(k) - (tracks[k - at].0 + tracks[k - at].1 + edge[0] + from))).collect();
            }
            if flip {
                tracks.reverse();
                tracks.iter_mut().for_each(|t| t.0 = whole - t.0 - t.1);
            }
            Some(Lent { count, names, areas, gap: axis.gap, tracks: Some(tracks), level })
        });
        use std::hash::Hasher;
        let mut h = std::hash::DefaultHasher::new();
        axes.iter().for_each(|l| hash_of(l, &mut h, false));
        let lines = h.finish();
        axes.iter().for_each(|l| hash_of(l, &mut h, true));
        self.leases.insert(c.id, Rc::new(Lease { axes, mark: [lines, h.finish()] }));
    }

    /// What tells this box from itself on other tracks, for what is remembered of it.
    pub(super) fn lease_mark(&self, b: &LBox, sizes: bool) -> u64 {
        if self.leases.is_empty() {
            return 0;
        }
        self.leases.get(&b.id).map_or(0, |l| l.mark[usize::from(sizes)])
    }

    /// Is there something in a box that keeps its shape and is as tall as a share of the box?
    fn leans(&self, b: &LBox) -> bool {
        let share = |s: Size| matches!(s, Size::Pct(_) | Size::Calc(..));
        b.children.iter().filter(|c| !matches!(c.kind, Kind::Text(_) | Kind::Br)).any(|c| match share(c.style.height) {
            true => c.style.width.is_auto() && self.ratio(c).is_some() || self.leans(c),
            false => (c.node.is_none() || matches!(c.kind, Kind::Inline)) && self.leans(c),
        })
    }

    /// The height an item is stretched to in an area so tall, if it is.
    fn filled(&self, c: &LBox, (how, _): (Align, bool), area_w: f32, area_h: f32) -> Option<f32> {
        let s = &c.style;
        if is_sub(c, 1) {
            return Some((area_h - self.px_vextra(s, area_w) - s.margin[0].or0(area_w) - s.margin[2].or0(area_w)).max(0.0));
        }
        let free = (s.height.is_auto() || c.own_size.1) && !s.height_fit && !s.margin[0].is_auto() && !s.margin[2].is_auto();
        if !free || !fills(c, how) || (how == Align::Normal && s.aspect_ratio != 0.0) {
            return None;
        }
        let (least, most) = self.limits_h(s, area_w, Some(area_h));
        Some((area_h - self.px_vextra(s, area_w) - s.margin[0].or0(area_w) - s.margin[2].or0(area_w)).max(0.0).clamp(least, most))
    }

    /// The height of an item's content that is certain before it is laid out, in an area so tall if that is known.
    fn sure_height(&self, c: &LBox, how: (Align, bool), area_w: f32, area_h: Option<f32>) -> Option<f32> {
        area_h.and_then(|h| self.filled(c, how, area_w, h)).or_else(|| if c.style.height.is_auto() { None } else { self.known_height(c, area_w, area_h) })
    }

    /// The content width of an item in its area (6.2, 11); none for a replaced box left to itself.
    fn item_width(&mut self, c: &LBox, hows: [(Align, bool); 2], area_w: f32, area_h: Option<f32>) -> Option<f32> {
        let s = c.style.clone();
        let room = area_w - self.px_hextra(&s, area_w) - s.margin[1].or0(area_w) - s.margin[3].or0(area_w);
        if is_sub(c, 0) {
            return Some(room.max(0.0));
        }
        let free = (s.width.is_auto() || c.own_size.0) && !s.margin[1].is_auto() && !s.margin[3].is_auto();
        let how = hows[0].0;
        let fill = free && fills(c, how);
        let shaped = if s.width.is_auto() && how != Align::Stretch {
            let tall = self.sure_height(c, hows[1], area_w, area_h);
            self.ratio(c).zip(tall).map(|(r, h)| self.across(c, r, h, area_w))
        } else {
            None
        };
        if let Some(w) = shaped {
            return Some(self.limit_w(c, w, area_w));
        }
        if fill {
            let w = self.limit_w(c, room.max(0.0), area_w);
            return Some(if c.is_table() { w.max(self.intrinsic_content(c).0) } else { w });
        }
        if c.is_replaced() {
            return None;
        }
        self.shrink_width(c, area_w)
    }

    /// What the items of a grid, and those of subgrids in it, ask of the columns.
    fn column_asks(&mut self, children: &[LBox], st: &Style, plan: &Plan, win: Window, rows: Option<f32>, rtl: bool, out: &mut Vec<Ask>) {
        let gap = plan.axes[0].gap;
        for cell in &plan.cells {
            let c = &children[cell.i];
            let s = c.style.clone();
            let (at, more) = win.of(cell.at[0], cell.span[0], gap);
            if is_sub(c, 0) || is_sub(c, 1) {
                self.lend(plan, cell, c, st.rtl, 0.0);
            }
            let tall = plan.axes[1].certain(cell.at[1], cell.span[1], rows);
            if is_sub(c, 0) {
                let edge = edges(&s, 0, rtl, 0.0);
                edge_asks(at, cell.span[0], [edge[0] + more[0], edge[1] + more[1]], out);
                let lease = self.leases.get(&c.id).cloned();
                let inner_h = self.sure_height(c, wishes(st, &s)[1], 0.0, tall);
                let sub = self.grid_place(&s, &c.children, [None, inner_h], [None, None], lease.as_deref());
                let inner = win.inner(cell.at[0], cell.span[0], gap, s.rtl != st.rtl, edge);
                self.column_asks(&c.children, &s, &sub, inner, inner_h, rtl, out);
                continue;
            }
            let was = std::mem::replace(&mut self.tall, tall);
            let sure = self.sure_height(c, wishes(st, &s)[1], 0.0, tall);
            let (min, max) = self.outer_widths(c, sure);
            self.tall = was;
            let around = self.px_hextra(&s, 0.0) + s.margin[1].or0(0.0) + s.margin[3].or0(0.0);
            let adj = if s.border_box { self.px_hextra(&s, 0.0) } else { 0.0 };
            let (least, content) = match (s.width, s.min_width) {
                (Size::Px(_) | Size::Min | Size::Max, _) => (min, false),
                (_, Size::Auto) => (around, !scrolls(s.overflow_x)),
                (_, m) if m.by_content() => (min, false),
                (_, m) => (around + (m.or0(0.0) - adj).max(0.0), false),
            };
            let more = more[0] + more[1];
            out.push(Ask { at, span: cell.span[0], least: (least + more).max(0.0), content, min: (min + more).max(0.0), max: (max + more).max(0.0), line: None });
        }
    }

    /// The items of a grid in their places, and how wide its columns are for a content box so wide.
    fn grid_columns(&mut self, b: &LBox, children: &[LBox], cw: f32, known_h: Option<f32>, least_h: Option<f32>) -> Plan {
        let st = b.style.clone();
        let lease = self.leases.get(&b.id).cloned();
        let mut plan = self.grid_place(&st, children, [Some(cw), known_h], [None, least_h], lease.as_deref());
        let mut asks = Vec::new();
        if !plan.axes[0].lent {
            let win = Window::all(&plan.axes[0]);
            self.column_asks(children, &st, &plan, win, known_h, st.rtl, &mut asks);
        }
        plan.axes[0].size(&asks, Room::Px(cw), matches!(st.justify_content, Justify::Normal | Justify::Stretch));
        let spare = cw - plan.axes[0].total();
        plan.axes[0].set_out(spare, st.justify_content, st.safety[3] == 1, st.rtl);
        plan
    }

    /// The narrowest and the widest a grid's content wants to be.
    pub(super) fn grid_intrinsic(&mut self, b: &LBox) -> (f32, f32) {
        let st = b.style.clone();
        let lease = self.leases.get(&b.id).cloned();
        let tall = self.tall;
        // Of its width only the limits may be known.
        let adj = if st.border_box { self.px_hextra(&st, 0.0) } else { 0.0 };
        let limit = |s: Size| if let Size::Px(v) = s { Some((v - adj).max(0.0)) } else { None };
        let mut plan = self.grid_place(&st, &b.children, [None, tall], [None, None], lease.as_deref());
        if plan.axes[0].lent && !plan.axes[0].starts.is_empty() {
            let w = plan.axes[0].area(0, plan.axes[0].sizes.len());
            return (w, w);
        }
        // A box that keeps its shape is as wide as its least height asks.
        let mut least_w = limit(st.min_width);
        if let (Some(r), Size::Px(_)) = (self.ratio(b), st.min_height) {
            least_w = Some(self.across(b, r, self.limits_h(&st, 0.0, None).0, 0.0).max(least_w.unwrap_or(0.0)));
        }
        if st.grid_columns.repeat.is_some() && !st.grid_columns.subgrid && (limit(st.max_width).is_some() || least_w.is_some()) {
            // The number of columns follows from the limits, but shares are not taken of them.
            plan = self.grid_place(&st, &b.children, [limit(st.max_width).map(|m| m.max(least_w.unwrap_or(0.0))), tall], [least_w, None], lease.as_deref());
            plan.axes[0].gap = st.gap.1.or0(0.0);
        }
        let mut asks = Vec::new();
        let win = Window::all(&plan.axes[0]);
        self.column_asks(&b.children, &st, &plan, win, tall, st.rtl, &mut asks);
        plan.axes[0].lent = false;
        let [least, most] = [Room::Least, Room::Most(0.0, f32::INFINITY)].map(|r| {
            plan.axes[0].size(&asks, r, false);
            plan.axes[0].total()
        });
        (least, most.max(least))
    }

    /// What one item asks of the rows, given how tall it is.
    fn row_ask(&self, c: &LBox, how: (Align, bool), seen: Measured, area_w: f32, at: usize, span: usize, more: [f32; 2]) -> Ask {
        let s = &c.style;
        let around = self.px_vextra(s, area_w) + s.margin[0].or0(area_w) + s.margin[2].or0(area_w);
        let h = seen.h + around;
        let adj = if s.border_box { self.px_vextra(s, area_w) } else { 0.0 };
        let (least, content) = match (s.height, s.min_height) {
            (Size::Px(_), _) => (h, false),
            (_, Size::Auto) => (around, !scrolls(s.overflow_y)),
            (_, m) if m.by_content() => (h, false),
            (_, m) => (around + (m.or0(0.0) - adj).max(0.0), false),
        };
        let border = seen.h + self.px_vextra(s, area_w);
        let free = !s.margin[0].is_auto() && !s.margin[2].is_auto();
        // Its bottom edge stands in for a baseline that it has not.
        let line = match how.0 {
            Align::Baseline if free => Some((0, more[0] + s.margin[0].or0(area_w) + seen.first.unwrap_or(border))),
            Align::LastBaseline if free => Some((1, more[1] + s.margin[2].or0(area_w) + border - seen.last.unwrap_or(border))),
            _ => None,
        };
        let more = more[0] + more[1];
        Ask { at, span, least: (least + more).max(0.0), content, min: (h + more).max(0.0), max: (h + more).max(0.0), line }
    }

    /// What the items of a subgrid ask of the rows of the grid it is in.
    fn rows_of_sub(&mut self, c: &LBox, w: f32, edge: [f32; 2], win: Window, out: &mut Vec<Ask>) {
        edge_asks(win.from, win.count, edge, out);
        let st = c.style.clone();
        let plan = self.grid_columns(c, &c.children, w, None, None);
        for cell in &plan.cells {
            let k = &c.children[cell.i];
            let (at, more) = win.of(cell.at[1], cell.span[1], plan.axes[1].gap);
            let area_w = plan.axes[0].area(cell.at[0], cell.span[0]);
            let hows = wishes(&st, &k.style);
            if is_sub(k, 0) || is_sub(k, 1) {
                self.lend(&plan, cell, k, st.rtl, area_w);
            }
            let w = self.item_width(k, hows, area_w, None);
            if is_sub(k, 1) {
                let edge = edges(&k.style, 1, st.rtl, area_w);
                let inner = win.inner(cell.at[1], cell.span[1], plan.axes[1].gap, false, edge);
                self.rows_of_sub(k, w.unwrap_or(0.0), inner.edge, inner, out);
                continue;
            }
            let seen = self.seen(k, area_w, None, w);
            out.push(self.row_ask(k, hows[1], seen, area_w, at, cell.span[1], more));
        }
    }

    /// How tall an item is at its width, and where its baselines are, from a copy of it.
    fn seen(&mut self, c: &LBox, area_w: f32, area_h: Option<f32>, w: Option<f32>) -> Measured {
        let w = match w {
            Some(w) => w,
            None => match self.spec_width(c, area_w) {
                Some(w) => self.limit_w(c, w, area_w),
                None => {
                    let h = self.known_height(c, area_w, area_h);
                    let w = self.natural_size(c, h, area_w, area_h).0;
                    self.limit_w(c, w, area_w)
                }
            },
        };
        self.measure(c, area_w, area_h, w, false)
    }

    /// Lay out the items of a grid container. Returns the height of its content.
    pub(super) fn layout_grid(&mut self, b: &mut LBox, spec_h: Option<f32>, cb_h: Option<f32>) -> f32 {
        let st = b.style.clone();
        let (cx, cy, cw) = (b.x, b.y, b.w);
        // The height that shares of it are taken of.
        let known_h = spec_h.filter(|_| !b.loose);
        let (low, top) = if b.forced_h.is_some() || b.natural { (0.0, f32::INFINITY) } else { self.limits_h(&st, b.w + b.hextra(), cb_h) };
        let mut children = std::mem::take(&mut b.children);
        let room_h = spec_h.or((top.is_finite()).then_some(top));
        let mut plan = self.grid_columns(b, &children, cw, room_h.filter(|_| st.grid_rows.repeat.is_some()).or(known_h), Some(low).filter(|l| *l > 0.0));
        let share = |s: Size| matches!(s, Size::Pct(_) | Size::Calc(..));
        if known_h.is_none() && share(st.gap.0) {
            plan.axes[1].gap = st.gap.0.or0(0.0);
        }

        let n = plan.cells.len();
        let hows: Vec<[(Align, bool); 2]> = plan.cells.iter().map(|c| wishes(&st, &children[c.i].style)).collect();
        // A box that keeps its shape may be wider once its row is known, and then the columns too (12.1).
        let shaped = |me: &Self, c: &LBox, how: (Align, bool)| {
            let s = &c.style;
            let own = me.ratio(c).is_some() && s.width.is_auto() && (share(s.height) || share(s.max_height) || share(s.min_height) || (how.0 == Align::Stretch && s.height.is_auto()));
            own || (s.width.is_auto() && (share(s.height) || (s.height.is_auto() && fills(c, how.0))) && me.leans(c))
        };
        let mut again = !plan.axes[0].lent && plan.cells.iter().zip(&hows).any(|(cell, how)| shaped(self, &children[cell.i], how[1]) && plan.axes[1].certain(cell.at[1], cell.span[1], known_h).is_none());
        let stretch = matches!(st.align_content, Justify::Normal | Justify::Stretch);
        let mut widths: Vec<Option<f32>> = vec![None; n];
        let mut seen: Vec<Option<Measured>> = vec![None; n];
        // Items that have been laid out for good but for their height.
        let mut laid = vec![false; n];
        let mut height;
        loop {
            // ── how tall the items are in their columns ──
            let mut asks: Vec<Ask> = Vec::with_capacity(n);
            for (k, cell) in plan.cells.iter().enumerate() {
                let c = &mut children[cell.i];
                let area_w = plan.axes[0].area(cell.at[0], cell.span[0]);
                if is_sub(c, 0) || is_sub(c, 1) {
                    self.lend(&plan, cell, c, st.rtl, area_w);
                }
                let certain = plan.axes[1].certain(cell.at[1], cell.span[1], known_h);
                widths[k] = self.item_width(c, hows[k], area_w, certain);
                if plan.axes[1].lent {
                    continue;
                }
                if is_sub(c, 1) {
                    let edge = edges(&c.style, 1, st.rtl, area_w);
                    let win = Window::all(&plan.axes[1]).inner(cell.at[1], cell.span[1], plan.axes[1].gap, false, edge);
                    self.rows_of_sub(c, widths[k].unwrap_or(0.0), win.edge, win, &mut asks);
                    continue;
                }
                // Where the height of its rows is certain it has no say in it.
                let level = matches!(hows[k][1].0, Align::Baseline | Align::LastBaseline);
                if certain.is_some() && !level {
                    continue;
                }
                let s = &c.style;
                let plain = !self.measuring && !again && !height_sensitive(c) && !c.is_table() && !is_sub(c, 0) && self.ratio(c).is_none() && ![s.height, s.min_height, s.max_height].into_iter().any(|v| share(v) || v.by_content());
                let m = if plain {
                    // Nothing in it depends on its height: it is laid out for good at once.
                    self.layout_block(c, 0.0, area_w, certain, 0.0, &mut Floats::new(), widths[k]);
                    laid[k] = true;
                    let (first, last) = baselines(c);
                    Measured { h: c.h, first, last }
                } else {
                    self.seen(c, area_w, certain, widths[k])
                };
                seen[k] = Some(m);
                asks.push(self.row_ask(c, hows[k][1], m, area_w, cell.at[1], cell.span[1], [0.0; 2]));
            }

            // ── the rows ──
            let rows = &mut plan.axes[1];
            if rows.lent {
                height = spec_h.unwrap_or_else(|| if rows.sizes.is_empty() { 0.0 } else { rows.area(0, rows.sizes.len()) });
                break;
            }
            // Those that stand on one line are moved down to it, and take so much more room (12.5, 1).
            if asks.iter().any(|a| a.line.is_some()) {
                rows.level = [vec![NO_LINE; rows.tracks.len()], vec![NO_LINE; rows.tracks.len()]];
                let of = |a: &Ask, k: usize| if k == 0 { a.at } else { a.at + a.span - 1 };
                for a in &asks {
                    if let Some((k, line)) = a.line {
                        let r = of(a, k);
                        rows.level[k][r] = rows.level[k][r].max(line);
                    }
                }
                for a in &mut asks {
                    if let Some((k, line)) = a.line {
                        let shim = rows.level[k][of(a, k)] - line;
                        (a.least, a.min, a.max) = (a.least + shim, a.min + shim, a.max + shim);
                    }
                }
            }
            rows.size(&asks, spec_h.map_or(Room::Most(low, top), Room::Px), stretch);
            height = spec_h.unwrap_or_else(|| rows.total().clamp(low, top));
            // Grid 1, 7.2.1: a row that is a share of a height not yet known counts as "auto" while
            // the height is found, and is then that share of it.
            let shares = |t: &Track<Size>| [&t.min, &t.max].iter().any(|b| matches!(b, Bound::Len(s) | Bound::Fit(s) if share(*s)));
            // Flexible rows that want less than all of it find their share of it then, too (12.7.1).
            let flex = rows.tracks.iter().filter_map(|t| if let Bound::Fr(f) = t.max { Some(f) } else { None });
            let partly = spec_h.is_none() && flex.clone().next().is_some() && flex.sum::<f32>() < 1.0;
            if known_h.is_none() && (share(st.gap.0) || partly || rows.tracks.iter().any(shares)) {
                rows.gap = st.gap.0.or0(height);
                rows.size(&asks, Room::Px(height), stretch);
            }
            let spare = height - rows.total();
            rows.set_out(spare, st.align_content, st.safety[0] == 1, false);

            if !std::mem::take(&mut again) {
                break;
            }
            // ── once more, now that the rows are known ──
            let mut asks = Vec::new();
            let win = Window::all(&plan.axes[0]);
            self.column_asks(&children, &st, &plan, win, known_h, st.rtl, &mut asks);
            plan.axes[1].starts.clear();
            plan.axes[0].size(&asks, Room::Px(cw), matches!(st.justify_content, Justify::Normal | Justify::Stretch));
            let spare = cw - plan.axes[0].total();
            plan.axes[0].set_out(spare, st.justify_content, st.safety[3] == 1, st.rtl);
        }

        // ── every item gets its size and its place (10, 11) ──
        // The first and last baseline of each item, on the page.
        let mut lines: Vec<(f32, f32)> = vec![(0.0, 0.0); n];
        // Of the items only the first and the last one, by rows, count for the container's own baselines.
        let spot = |k: &usize| (plan.cells[*k].at[1], plan.cells[*k].at[0]);
        let (first_item, last_item) = ((0..n).min_by_key(spot), (0..n).max_by_key(spot));
        for (k, cell) in plan.cells.iter().enumerate() {
            let c = &mut children[cell.i];
            let s = c.style.clone();
            let [cols, rows] = &plan.axes;
            let (area_w, area_h) = (cols.area(cell.at[0], cell.span[0]), rows.area(cell.at[1], cell.span[1]));
            if self.measuring && Some(k) != first_item && Some(k) != last_item {
                continue;
            }
            if is_sub(c, 0) || is_sub(c, 1) {
                self.lend(&plan, cell, c, st.rtl, area_w);
            }
            let target = self.filled(c, hows[k][1], area_w, area_h);
            if laid[k] {
                // What it is stretched to counts as its height for what is moved in it by a share of that.
                c.follows &= target.is_none();
                if let Some(h) = target.filter(|h| (h - c.h).abs() > 0.01) {
                    self.set_height(c, None, h, false, area_w, None, None);
                }
            } else {
                let w = if self.ratio(c).is_some() { self.item_width(c, hows[k], area_w, Some(area_h)) } else { widths[k] };
                if self.measuring {
                    let m = match seen[k] {
                        Some(m) => m,
                        None => self.seen(c, area_w, Some(area_h), w),
                    };
                    (c.p, c.b, c.m) = ([0, 1, 2, 3].map(|i| s.padding[i].or0(area_w)), [0, 1, 2, 3].map(|i| s.bw(i)), [0, 1, 2, 3].map(|i| s.margin[i].or0(area_w)));
                    (c.x, c.y, c.w, c.h) = (c.m[3] + c.b[3] + c.p[3], c.b[0] + c.p[0], w.unwrap_or(0.0), target.unwrap_or(m.h));
                    seen[k] = Some(m);
                } else {
                    c.forced_h = target;
                    self.layout_block(c, 0.0, area_w, Some(area_h), 0.0, &mut Floats::new(), w);
                    c.forced_h = None;
                }
            }
            let own = if self.measuring && !laid[k] { seen[k].map_or((None, None), |m| (m.first, m.last)) } else { baselines(c) };
            let border_h = c.outer_h() - c.m[0] - c.m[2];
            let (first, last) = (own.0.unwrap_or(border_h), own.1.unwrap_or(border_h));
            // Margins that are `auto` take the room before any alignment does.
            let free = [area_w - c.outer_w(), area_h - c.outer_h()];
            let (before, after) = if st.rtl { (1, 3) } else { (3, 1) };
            let mut off = [0.0; 2];
            for (a, (m0, m1)) in [(before, after), (0, 2)].into_iter().enumerate() {
                let (a0, a1) = (s.margin[m0].is_auto(), s.margin[m1].is_auto());
                if a0 || a1 {
                    let each = free[a].max(0.0) / f32::from(u8::from(a0) + u8::from(a1));
                    if a0 {
                        c.m[m0] = each;
                        off[a] = each;
                    }
                    if a1 {
                        c.m[m1] = each;
                    }
                    continue;
                }
                let (how, safe) = hows[k][a];
                off[a] = match how {
                    _ if (if a == 0 { is_sub(c, 0) } else { is_sub(c, 1) }) => 0.0,
                    _ if safe && free[a] < 0.0 => 0.0,
                    Align::Baseline if a == 1 && !rows.level[0].is_empty() => (rows.level[0][cell.at[1]] - first - c.m[0]).max(0.0),
                    Align::LastBaseline if a == 1 && !rows.level[1].is_empty() => free[1] - (rows.level[1][cell.at[1] + cell.span[1] - 1] - (border_h - last) - c.m[2]).max(0.0),
                    how => free[a] * lead(how, a, st.rtl, s.rtl),
                };
            }
            let border_w = c.outer_w() - c.m[1] - c.m[3];
            let x = cols.starts[cell.at[0]] + off[0];
            // Where its border edge goes, and where it is now: laid out with its margin edge at the left.
            let m = [s.margin[before].or0(area_w), s.margin[3].or0(area_w)];
            let left = if st.rtl { cw - x - m[0] - border_w } else { x + m[0] };
            let y = rows.starts[cell.at[1]] + off[1] + s.margin[0].or0(area_w);
            lines[k] = (cy + y + first, cy + y + last);
            if !self.measuring || laid[k] {
                shift(c, cx + left - (c.x - c.p[3] - c.b[3]), cy + y - (c.y - c.p[0] - c.b[0]));
                if !self.measuring && own.0.is_some() {
                    let own = baselines(c);
                    lines[k] = (own.0.unwrap_or(lines[k].0), own.1.unwrap_or(lines[k].1));
                }
            }
        }
        // 10.6: the baseline that items of the first row share, else that of the first item; the last one likewise.
        let end = |last: bool| {
            let rows = &plan.axes[1];
            let reach = plan.cells.iter().map(|c| if last { c.at[1] + c.span[1] - 1 } else { c.at[1] });
            let r = if last { reach.max() } else { reach.min() }?;
            let shared = |k: usize| rows.level[k].get(r).filter(|v| **v > NO_LINE).map(|v| cy + rows.starts[r] + if k == 0 { *v } else { rows.sizes[r] - v });
            let (one, other) = if last { (1, 0) } else { (0, 1) };
            shared(one).or_else(|| shared(other)).or_else(|| if last { Some(lines[last_item?].1) } else { Some(lines[first_item?].0) })
        };
        (b.baseline, b.last_baseline) = (end(false), end(true));

        if !self.measuring {
            let at = |a: &Axis| a.starts.iter().copied().zip(a.sizes.iter().copied()).collect();
            let [c, r] = &plan.axes;
            b.tracks = Some(Box::new(Tracks { at: [at(c), at(r)], before: [c.before, r.before], repeats: [c.repeats, r.repeats], lent: [c.lent, r.lent] }));
        }
        let all = if plan.axes[1].lent || spec_h.is_none() { height } else { plan.axes[1].total() };
        // 9: those that are placed absolutely. They stand as if they were alone in their area, that
        // is the grid's content box if something else is what they are placed against.
        let held = Held { axes: plan.axes, rtl: st.rtl };
        for c in children.iter_mut().filter(|c| c.style.is_abs()) {
            let s = c.style.clone();
            let inside = st.contains_abs() && s.position != Position::Fixed;
            let [x, y] = if inside { held.area(&s.grid_place, &b.p, [cw + b.p[1] + b.p[3], height + b.p[0] + b.p[2]]) } else { [(b.p[3], b.p[3] + cw), (b.p[0], b.p[0] + height)] };
            let hows = wishes(&st, &s);
            let part = [0, 1].map(|a| lead(hows[a].0, a, st.rtl, s.rtl));
            let part = [if st.rtl { 1.0 - part[0] } else { part[0] }, part[1]];
            let size = [x.1 - x.0, y.1 - y.0];
            c.static_pos = (cx - b.p[3] + x.0 + part[0] * size[0], cy - b.p[0] + y.0 + part[1] * size[1]);
            c.anchor = flex::Anchor { part, room: [hows[0].1.then_some(size[0]), hows[1].1.then_some(size[1])] };
        }
        b.held = (!self.measuring && st.contains_abs()).then(|| Rc::new(held));
        b.children = children;
        all
    }
}

/// Is what does not fit scrolled? A box that only cuts it off counts as one that shows all.
fn scrolls(o: Overflow) -> bool {
    !matches!(o, Overflow::Visible | Overflow::Clip)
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
