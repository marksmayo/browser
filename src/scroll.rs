//! Boxes that scroll by themselves: how far what is in them reaches, and moving it.
//!
//! Layout puts everything where it is with nothing scrolled. `settle` then moves what is in each
//! such box to where the user or a script scrolled it, so that painting, pointing and scripts all
//! find it where it shows. Scrolling on moves it again, without a new layout. Sticky boxes are moved
//! the same way, in such a box or in the window.

use crate::css::{Overflow, Position};
use crate::dom::{Dom, NodeId};
use crate::layout::{clip_box, nudge, nudge_lines, shift, FragKind, LBox, Rect};

/// What there is to say about a box that clips what is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Port {
    /// How far it is scrolled.
    pub at: (f32, f32),
    /// The size of all that is in it, no less than its own.
    pub size: (f32, f32),
    /// Whether sticky boxes in it are to be held in view.
    pins: bool,
}

/// A sticky box.
#[derive(Clone, Copy, Debug)]
pub struct Pin {
    /// How far it can go up, right, down and left without leaving its parent.
    room: [f32; 4],
    /// How far it is moved now.
    held: (f32, f32),
}

/// Of the whole page, if it has sticky boxes that the window holds: how far they think it is scrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window(f32, f32);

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
    // Grid 1, 5.1: the tracks count whether or not something is in them.
    if let Some(t) = &b.tracks {
        let end = |a: usize| t.at[a].iter().map(|t| t.0 + t.1).fold(0.0, f32::max);
        far = (if b.style.rtl { far.0 } else { far.0.max(b.x + end(0) + b.p[1]) }, far.1.max(b.y + end(1) + b.p[2]));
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
    b.window = pins(b).then_some(Window(f32::NAN, f32::NAN));
    less
}

/// Hold the sticky boxes of a page in view in the window, which is scrolled to `at`.
pub fn window(b: &mut LBox, at: (f32, f32), size: (f32, f32)) {
    if !settled(b, at) {
        b.window = Some(Window(at.0, at.1));
        hold(b, (at.0, at.1, at.0 + size.0, at.1 + size.1), true);
    }
}

/// Whether there is nothing for `window` to do.
pub fn settled(b: &LBox, at: (f32, f32)) -> bool {
    b.window.is_none_or(|w| w == Window(at.0, at.1))
}

fn settle_in(b: &mut LBox, dom: &Dom, less: &mut Vec<(NodeId, (f32, f32))>) {
    each(b, &mut |c| settle_in(c, dom, less));
    let Some(n) = b.node.filter(|&n| n != usize::MAX && b.style.overflow != Overflow::Visible) else { return };
    // Fields scroll their text themselves.
    if matches!(dom.tag(n), "input" | "textarea") {
        return;
    }
    let size = size(b);
    // What stands in the box itself can go wherever that scrolls to.
    let (o, own, p) = (b.padding_box(), room(b), b.p);
    each(b, &mut |c| {
        let (r, m) = (c.border_box(), c.style.margin.map(|m| m.or0(own.0).max(0.0)));
        if let Some(pin) = &mut c.pin {
            pin.room[1] = (o.0 + size.0.max(own.0) - p[1] - r.2 - m[1]).max(0.0);
            pin.room[2] = (o.1 + size.1.max(own.1) - p[2] - r.3 - m[2]).max(0.0);
        }
    });
    let pins = pins(b);
    b.port = Some(Port { at: (0.0, 0.0), size, pins });
    if pins {
        hold_in(b);
    }
    if let Some(&at) = dom.scrolls.get(&n) {
        move_to(b, at);
        let now = b.port.map_or((0.0, 0.0), |p| p.at);
        if now != at {
            less.push((n, now));
        }
    }
}

/// Say how far a sticky box can go in the content of its parent, which is `area`.
pub fn pin(c: &mut LBox, area: Rect) {
    // The margins that the page asked for: those in use may have been stretched to fill the line.
    let (r, m) = (c.border_box(), c.style.margin.map(|m| m.or0(area.2 - area.0).max(0.0)));
    let room = [r.1 - m[0] - area.1, area.2 - r.2 - m[1], area.3 - r.3 - m[2], r.0 - m[3] - area.0].map(|v| v.max(0.0));
    c.pin = Some(Box::new(Pin { room, held: (0.0, 0.0) }));
}

/// Are there sticky boxes in this one that are not another's?
fn pins(b: &LBox) -> bool {
    b.children.iter().chain(atoms(b)).any(|c| c.pin.is_some() || c.port.is_none() && pins(c))
}

fn hold_in(b: &mut LBox) {
    let (v, p) = (b.padding_box(), b.p);
    hold(b, (v.0 + p[3], v.1 + p[0], v.2 - p[1], v.3 - p[2]), false);
}

/// Move the sticky boxes in this one to where they can be seen in `view`, those further out first.
fn hold(b: &mut LBox, view: Rect, window: bool) {
    each(b, &mut |c| {
        // What is placed in the window itself does not scroll with it.
        if window && c.style.position == Position::Fixed {
            return;
        }
        if let Some(mut pin) = c.pin.take() {
            let r = c.border_box();
            let r = (r.0 - pin.held.0, r.1 - pin.held.1, r.2 - pin.held.0, r.3 - pin.held.1);
            let size = (view.2 - view.0, view.3 - view.1);
            let edge = |i: usize| c.style.offset[i].known(Some(if i % 2 == 0 { size.1 } else { size.0 }));
            // The top and the left have the last word.
            let along = |first: Option<f32>, last: Option<f32>, at: (f32, f32), view: (f32, f32), room: (f32, f32)| {
                let by = last.map_or(0.0, |e| (view.1 - e - at.1).min(0.0).max(-room.0));
                first.map_or(by, |e| by + (view.0 + e - at.0 - by).max(0.0).min((room.1 - by).max(0.0)))
            };
            let held = (
                along(edge(3), edge(1), (r.0, r.2), (view.0, view.2), (pin.room[3], pin.room[1])),
                along(edge(0), edge(2), (r.1, r.3), (view.1, view.3), (pin.room[0], pin.room[2])),
            );
            shift(c, held.0 - pin.held.0, held.1 - pin.held.1);
            pin.held = held;
            c.pin = Some(pin);
        }
        if c.port.is_none() {
            hold(c, view, window);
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
    let holds = b.style.contains_abs();
    nudge_lines(b, by.0, by.1);
    slide(b, by, holds, b.style.contains_fixed());
    if port.pins {
        hold_in(b);
    }
    true
}

/// Move all that is in a box, but not what is placed by one further out. `holds` and `fixed` say whether
/// what is placed absolutely, or in the window, is placed by a box that moves too.
fn slide(b: &mut LBox, by: (f32, f32), holds: bool, fixed: bool) {
    each(b, &mut |c| {
        if if c.style.position == Position::Fixed { !fixed } else { c.style.is_abs() && !holds } {
            return;
        }
        nudge(c, by.0, by.1);
        nudge_lines(c, by.0, by.1);
        slide(c, by, holds || c.style.contains_abs(), fixed || c.style.contains_fixed());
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

/// The corner of a box that it is made larger and smaller by, if the page lets that be done: only
/// of one that does not show what sticks out of it (UI 4, 5.1).
pub fn grip(b: &LBox) -> Option<Rect> {
    let st = &b.style;
    if st.rare.is_empty() || st.word(crate::css::Prop::Resize).is_empty() || st.overflow == Overflow::Visible {
        return None;
    }
    let p = b.padding_box();
    (p.2 - p.0 >= GRIP && p.3 - p.1 >= GRIP).then_some((p.2 - GRIP, p.3 - GRIP, p.2, p.3))
}
pub const GRIP: f32 = 15.0;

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
