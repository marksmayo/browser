//! Boxes that scroll by themselves: how far what is in them reaches, and moving it.
//!
//! Layout puts everything where it is with nothing scrolled. `settle` then moves what is in each
//! such box to where the user or a script scrolled it, so that painting, pointing and scripts all
//! find it where it shows. Scrolling on moves it again, without a new layout.

use crate::css::{Overflow, Position};
use crate::dom::{Dom, NodeId};
use crate::layout::{clip_box, nudge, nudge_lines, shift, FragKind, LBox};

/// What there is to say about a box that clips what is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Port {
    /// How far it is scrolled.
    pub at: (f32, f32),
    /// The size of all that is in it, no less than its own.
    pub size: (f32, f32),
}

/// A sticky box in one that scrolls.
#[derive(Clone, Copy, Debug)]
pub struct Pin {
    /// How far below the top of the scrolled box it stays.
    top: f32,
    /// How far it can go without leaving its parent.
    room: f32,
    /// How far it is moved now.
    held: f32,
}

/// How wide the bar at the side of a scrolled box is, with the space around it.
pub const BAR: f32 = 10.0;

fn atoms(b: &LBox) -> impl Iterator<Item = &LBox> {
    b.lines.iter().flat_map(|l| &l.frags).filter_map(|f| if let FragKind::Atomic(a) = &f.kind { Some(&**a) } else { None })
}

fn each(b: &mut LBox, f: &mut dyn FnMut(&mut LBox)) {
    b.children.iter_mut().for_each(&mut *f);
    for l in &mut b.lines {
        for frag in &mut l.frags {
            if let FragKind::Atomic(a) = &mut frag.kind {
                f(a);
            }
        }
    }
}

/// The room a box shows its content in: the size of its padding box.
pub fn room(b: &LBox) -> (f32, f32) {
    let p = b.padding_box();
    (p.2 - p.0, p.3 - p.1)
}

fn most(b: &LBox, size: (f32, f32)) -> (f32, f32) {
    let r = room(b);
    // Less than a pixel is a matter of rounding.
    let over = |all: f32, own: f32| if all - own < 1.0 { 0.0 } else { all - own };
    (over(size.0, r.0), over(size.1, r.1))
}

/// Whether the user can scroll it, sideways and down.
pub fn by_hand(b: &LBox) -> (bool, bool) {
    let Some(p) = &b.port else { return (false, false) };
    let (m, moves) = (most(b, p.size), |o| matches!(o, Overflow::Auto | Overflow::Scroll));
    (m.0 > 0.0 && moves(b.style.overflow_x), m.1 > 0.0 && moves(b.style.overflow_y))
}

/// The size of all that is in a box, as `scrollWidth` and `scrollHeight` tell it.
pub fn size(b: &LBox) -> (f32, f32) {
    let (o, own) = (b.padding_box(), room(b));
    // How far right and down it goes: what is in the flow, and what is placed by a box further out.
    let (mut far, mut loose) = ((f32::MIN, f32::MIN), (f32::MIN, f32::MIN));
    // Behind the content of the box itself there is its padding.
    for c in b.children.iter().filter(|c| !c.style.is_abs()) {
        let r = c.border_box();
        // The margin that the page asked for: the one in use may have been cut to fit.
        let side = c.m[1].max(c.style.margin[1].or0(b.w)).max(0.0);
        far = (far.0.max(r.2 + side + b.p[1]), far.1.max(r.3 + c.m[2].max(0.0) + b.p[2]));
    }
    for l in &b.lines {
        far.1 = far.1.max(l.y + l.h + b.p[2]);
        for f in &l.frags {
            far.0 = far.0.max(f.x + f.w + b.p[1]);
        }
    }
    reach(b, &mut far, &mut loose);
    if b.style.contains_abs() {
        far = (far.0.max(loose.0), far.1.max(loose.1));
    }
    (own.0.max(far.0 - o.0), own.1.max(far.1 - o.1))
}

fn reach(b: &LBox, far: &mut (f32, f32), loose: &mut (f32, f32)) {
    for l in &b.lines {
        for f in &l.frags {
            *far = (far.0.max(f.x + f.w), far.1.max(f.y + f.h));
        }
    }
    for c in b.children.iter().chain(atoms(b)) {
        if c.style.position == Position::Fixed {
            continue;
        }
        let r = c.border_box();
        let (mut own, mut out) = ((r.2, r.3), (f32::MIN, f32::MIN));
        reach(c, &mut own, &mut out);
        if c.style.contains_abs() {
            own = (own.0.max(out.0), own.1.max(out.1));
            out = (f32::MIN, f32::MIN);
        }
        if let Some(cut) = clip_box(c) {
            own = (own.0.min(cut.2.max(r.2)), own.1.min(cut.3.max(r.3)));
        }
        if let Some(m) = &c.matrix {
            let r = crate::effects::map_rect(m, (r.0, r.1, own.0, own.1));
            own = (r.2, r.3);
        }
        let to = if c.style.is_abs() { &mut *loose } else { &mut *far };
        *to = (to.0.max(own.0), to.1.max(own.1));
        *loose = (loose.0.max(out.0), loose.1.max(out.1));
    }
}

/// After a layout: find what can be scrolled, and scroll it to where it was. Answers which boxes
/// can no longer be scrolled that far, and how far they are now.
pub fn settle(b: &mut LBox, dom: &Dom) -> Vec<(NodeId, (f32, f32))> {
    let mut less = Vec::new();
    settle_in(b, dom, &mut less);
    less
}

fn settle_in(b: &mut LBox, dom: &Dom, less: &mut Vec<(NodeId, (f32, f32))>) {
    each(b, &mut |c| settle_in(c, dom, less));
    let Some(n) = b.node.filter(|&n| n != usize::MAX && b.style.overflow != Overflow::Visible) else { return };
    // Fields scroll their text themselves.
    if matches!(dom.tag(n), "input" | "textarea") {
        return;
    }
    pin(b);
    let size = size(b);
    b.port = Some(Port { at: (0.0, 0.0), size });
    if let Some(&at) = dom.scrolls.get(&n) {
        move_to(b, at);
        let now = b.port.map_or((0.0, 0.0), |p| p.at);
        if now != at {
            less.push((n, now));
        }
    }
}

/// Sticky boxes stay in view in the nearest box that scrolls, not in the window.
fn pin(b: &mut LBox) {
    each(b, &mut |c| {
        if let Some((top, end)) = c.stick.take() {
            c.pin = Some(Pin { top, room: (end - c.border_box().3).max(0.0), held: 0.0 });
        }
        if c.port.is_none() {
            pin(c);
        }
    });
}

/// Scroll a box as far as it goes towards `at`. Answers whether anything moved.
fn move_to(b: &mut LBox, at: (f32, f32)) -> bool {
    let Some(port) = b.port else { return false };
    let most = most(b, port.size);
    let to = (at.0.clamp(0.0, most.0).round(), at.1.clamp(0.0, most.1).round());
    let by = (port.at.0 - to.0, port.at.1 - to.1);
    if by == (0.0, 0.0) {
        return false;
    }
    b.port = Some(Port { at: to, ..port });
    let (top, holds) = (b.padding_box().1, b.style.contains_abs());
    nudge_lines(b, by.0, by.1);
    slide(b, by, holds, false, Some(top));
    true
}

/// Move all that is in a box, but not what is placed by one further out. `holds` and `fixed` say whether
/// what is placed absolutely, or in the window, is placed by a box that moves too.
fn slide(b: &mut LBox, by: (f32, f32), holds: bool, fixed: bool, top: Option<f32>) {
    each(b, &mut |c| {
        if if c.style.position == Position::Fixed { !fixed } else { c.style.is_abs() && !holds } {
            return;
        }
        nudge(c, by.0, by.1);
        nudge_lines(c, by.0, by.1);
        // Sticky boxes in a box that scrolls by itself are that one's.
        let inner = top.filter(|_| c.port.is_none());
        slide(c, by, holds || c.style.contains_abs(), fixed || c.style.fx.moves(), inner);
        if let (Some(top), Some(mut p)) = (top, c.pin) {
            let rest = c.border_box().1 - p.held;
            let held = (top + p.top - rest).clamp(0.0, p.room);
            shift(c, 0.0, held - p.held);
            p.held = held;
            c.pin = Some(p);
        }
    });
}

/// The box of an element that clips what is in it.
fn find(b: &mut LBox, n: NodeId) -> Option<&mut LBox> {
    if b.node == Some(n) && b.port.is_some() {
        return Some(b);
    }
    // First where it is, then the way there, as the way is borrowed for good.
    let at = b.children.iter().position(|c| holds(c, n));
    if let Some(i) = at {
        return find(&mut b.children[i], n);
    }
    for l in &mut b.lines {
        for f in &mut l.frags {
            if let FragKind::Atomic(a) = &mut f.kind {
                if holds(a, n) {
                    return find(a, n);
                }
            }
        }
    }
    None
}

fn holds(b: &LBox, n: NodeId) -> bool {
    b.node == Some(n) && b.port.is_some() || b.children.iter().chain(atoms(b)).any(|c| holds(c, n))
}

/// Scroll the box of an element, as far as it goes. Answers how far it is scrolled now, if it moved.
pub fn to(root: &mut LBox, n: NodeId, at: (f32, f32)) -> Option<(f32, f32)> {
    let b = find(root, n)?;
    move_to(b, at).then(|| b.port.map(|p| p.at)).flatten()
}

/// How far to scroll so that from `a` to `b` can be seen in a room from `from` to `to`: nothing if it can.
pub fn needed(a: f32, b: f32, from: f32, to: f32) -> f32 {
    if a < from || b - a > to - from {
        a - from
    } else if b > to {
        b - to
    } else {
        0.0
    }
}

/// The bars of a box, sideways and down: where the whole of each is and where its handle.
pub type Bar = ((f32, f32, f32, f32), (f32, f32, f32, f32));
pub fn bars(b: &LBox) -> [Option<Bar>; 2] {
    let (Some(p), (across, down)) = (&b.port, by_hand(b)) else { return [None, None] };
    if b.style.no_bars {
        return [None, None];
    }
    let (r, own) = (b.padding_box(), room(b));
    let handle = |long: f32, own: f32, all: f32, at: f32| {
        let size = (long * own / all).max(20.0).min(long);
        ((long - size) * at / (all - own), size)
    };
    let (long_x, long_y) = (own.0 - if down { BAR } else { 0.0 }, own.1 - if across { BAR } else { 0.0 });
    let x = across.then(|| {
        let (at, size) = handle(long_x, own.0, p.size.0, p.at.0);
        ((r.0, r.3 - BAR, r.0 + long_x, r.3), (r.0 + at, r.3 - BAR, r.0 + at + size, r.3))
    });
    let y = down.then(|| {
        let (at, size) = handle(long_y, own.1, p.size.1, p.at.1);
        ((r.2 - BAR, r.1, r.2, r.1 + long_y), (r.2 - BAR, r.1 + at, r.2, r.1 + at + size))
    });
    [x, y]
}

/// How far a box is scrolled when the handle of its bar is moved by `by` from where it is at `from`.
pub fn dragged(b: &LBox, down: bool, from: f32, by: f32) -> f32 {
    let (Some(p), own) = (&b.port, room(b)) else { return 0.0 };
    let Some((all, handle)) = bars(b)[down as usize] else { return from };
    let (long, size, over) = if down { (all.3 - all.1, handle.3 - handle.1, p.size.1 - own.1) } else { (all.2 - all.0, handle.2 - handle.0, p.size.0 - own.0) };
    from + by * over / (long - size).max(1.0)
}

/// What the boxes around an element leave of what is in it, those outside `end` aside.
pub fn cut_around(root: &LBox, dom: &Dom, n: NodeId, end: Option<NodeId>) -> Option<(f32, f32, f32, f32)> {
    let mut around = crate::map::HashSet::default();
    let mut cur = dom.up(n);
    while let Some(c) = cur {
        around.insert(c);
        cur = if Some(c) == end { None } else { dom.up(c) };
    }
    type Cut = Option<(f32, f32, f32, f32)>;
    fn go(b: &LBox, n: NodeId, around: &crate::map::HashSet<NodeId>, dom: &Dom, cut: Cut) -> Option<Cut> {
        if b.node == Some(n) {
            return Some(cut);
        }
        // A box of no element, or of one that is around the wanted one or may be further out than `end`.
        let mut cut = cut;
        if let Some(own) = clip_box(b).filter(|_| b.node.is_some_and(|c| around.contains(&c))) {
            cut = Some(cut.map_or(own, |c| (c.0.max(own.0), c.1.max(own.1), c.2.min(own.2), c.3.min(own.3))));
        }
        b.children.iter().chain(atoms(b)).filter(|c| c.node.is_none_or(|c| c == usize::MAX || dom.holds(c, Some(n)))).find_map(|c| go(c, n, around, dom, cut))
    }
    go(root, n, &around, dom, None).flatten()
}
