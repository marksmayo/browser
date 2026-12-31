//! The animation elements of SVG: `<animate>`, `<set>`, `<animateTransform>` and `<animateMotion>`
//! (SVG Animations 2). The common cases are here: values from `from`, `to`, `by` or `values`,
//! spread by `keyTimes` and `keySplines`; a time to begin, given as an offset or after another
//! animation, or on an event; a duration, a count of repeats, and `fill="freeze"`.

use crate::css::{Prop, Val};
use crate::dom::{Dom, Element, NodeData, NodeId};
use crate::map::HashMap;
use crate::style::Style;
use crate::svg::{find_id, href, is_svg, local, Cx};
use crate::vector::{flatten, point_at, segments, Mat};
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    /// The page's clock as last told, in milliseconds, and when a frame was last asked for.
    static CLOCK: Cell<f64> = const { Cell::new(0.0) };
    static LAST: Cell<f64> = const { Cell::new(f64::MIN) };
}

/// The time animations run by, in seconds since the page began.
pub fn now() -> f64 {
    CLOCK.get() / 1000.0
}

fn moves(tag: &str) -> bool {
    matches!(tag, "animate" | "animateTransform" | "animateMotion" | "set")
}

/// Tell the animations the page's time (in milliseconds). Answers nothing if no drawing of the
/// page is moving now; else whether a new frame is due, and how long until the next one is.
pub fn frame(dom: &Dom, now_ms: f64) -> Option<(bool, std::time::Duration)> {
    let at = now_ms / 1000.0;
    // Still to begin, or under way, or just over: what has ended is drawn once more as it ended.
    let alive = dom.nodes.iter().enumerate().any(|(i, n)| match &n.data {
        NodeData::Element(e) if e.ns.is_some() && moves(&e.tag) => timing(dom, i, 0).is_some_and(|(begin, _, active)| at <= begin + active + 0.2),
        _ => false,
    });
    if !alive {
        return None;
    }
    let last = LAST.get();
    // No more than thirty frames a second: every one is a drawing made afresh.
    let due = now_ms - last >= 33.0 || now_ms < last;
    if due {
        LAST.set(now_ms);
        CLOCK.set(now_ms);
    }
    Some((due, std::time::Duration::from_millis(33)))
}

/// A time as the animation elements write it: `2s`, `500ms`, `1.5`, `01:30`, `2min`.
fn clock(s: &str) -> Option<f64> {
    let s = s.trim();
    let (sign, s) = match s.strip_prefix('-') {
        Some(rest) => (-1.0, rest.trim()),
        None => (1.0, s.strip_prefix('+').unwrap_or(s).trim()),
    };
    if s.contains(':') {
        let mut total = 0.0;
        for part in s.split(':') {
            total = total * 60.0 + part.trim().parse::<f64>().ok()?;
        }
        return Some(sign * total);
    }
    let (num, by) = if let Some(n) = s.strip_suffix("ms") {
        (n, 0.001)
    } else if let Some(n) = s.strip_suffix("min") {
        (n, 60.0)
    } else if let Some(n) = s.strip_suffix('h') {
        (n, 3600.0)
    } else {
        (s.strip_suffix('s').unwrap_or(s), 1.0)
    };
    num.trim().parse::<f64>().ok().map(|v| sign * v * by)
}

/// A script's questions to an animation element, and what it tells it: `time` is the clock, `timing`
/// when it begins and how long it takes, `begin` and `end` make it do so `by` seconds from now.
pub fn ask(dom: &mut Dom, n: NodeId, what: &str, by: f64) -> Option<Vec<f64>> {
    match what {
        "time" => return Some(vec![now()]),
        "timing" => return timing(dom, n, 0).map(|t| vec![t.0, t.1]),
        "begin" => dom.begun.insert(n, (now() + by, f64::INFINITY)),
        _ => {
            let from = timing(dom, n, 0)?.0;
            dom.begun.insert(n, (from, now() + by))
        }
    };
    None
}

/// Something happened to an element: what waits for that begins.
pub fn happened(dom: &mut Dom, n: NodeId, event: &str) {
    let mut begun = Vec::new();
    for (a, node) in dom.nodes.iter().enumerate() {
        let NodeData::Element(e) = &node.data else { continue };
        if e.ns.is_none() || !moves(&e.tag) {
            continue;
        }
        for one in e.attr("begin").unwrap_or("").split(';').map(str::trim) {
            let (name, offset) = match one.find(['+', '-']) {
                Some(i) => (one[..i].trim(), clock(&one[i..]).unwrap_or(0.0)),
                None => (one, 0.0),
            };
            // `click`: on what it works on; `id.click`: on the element with that id.
            let on = match name.rsplit_once('.') {
                Some((id, e)) if e == event => find_id(dom, id),
                None if name == event => target(dom, a, e),
                _ => continue,
            };
            if on.is_some_and(|on| dom.holds(on, Some(n))) {
                begun.push((a, (now() + offset, f64::INFINITY)));
            }
        }
    }
    dom.begun.extend(begun);
}

/// The element an animation works on.
fn target(dom: &Dom, n: NodeId, e: &Element) -> Option<NodeId> {
    match local(href(e)) {
        Some(id) => find_id(dom, id),
        None => dom.up(n),
    }
}

/// When an animation begins, how long one run of it takes and how long it is active, in seconds.
/// Nothing if it never begins by itself.
fn timing(dom: &Dom, n: NodeId, depth: usize) -> Option<(f64, f64, f64)> {
    let e = dom.element(n)?;
    let dur = e.attr("dur").and_then(clock).filter(|d| *d > 0.0).unwrap_or(f64::INFINITY);
    let mut active = match (e.attr("repeatCount").map(str::trim), e.attr("repeatDur").map(str::trim)) {
        (Some("indefinite"), _) | (_, Some("indefinite")) => f64::INFINITY,
        (count, span) => {
            let by_count = count.and_then(|c| c.parse::<f64>().ok()).filter(|c| *c > 0.0).map(|c| dur * c);
            let by_span = span.and_then(clock);
            match (by_count, by_span) {
                (Some(a), Some(b)) => a.min(b),
                (a, b) => a.or(b).unwrap_or(dur),
            }
        }
    };
    // The time something began it, or the first of the times given that can be told beforehand.
    let told = dom.begun.get(&n);
    let begin = match e.attr("begin") {
        _ if told.is_some() => told.map_or(0.0, |t| t.0),
        None => 0.0,
        Some(list) => list.split(';').find_map(|one| {
            let one = one.trim();
            if let Some(t) = clock(one) {
                return Some(t);
            }
            // After another animation begins or ends: `id.end+1s`.
            let (id, rest) = one.split_once('.')?;
            let (edge, offset) = match rest.find(['+', '-']) {
                Some(i) => (rest[..i].trim(), clock(&rest[i..])?),
                None => (rest.trim(), 0.0),
            };
            if depth > 8 || !matches!(edge, "begin" | "end") {
                return None;
            }
            let other = find_id(dom, id.trim()).filter(|&n| moves(dom.tag(n)))?;
            let (b, _, a) = timing(dom, other, depth + 1)?;
            Some(if edge == "begin" { b } else { b + a } + offset)
        })?,
    };
    if let Some(end) = e.attr("end").and_then(clock) {
        active = active.min((end - begin).max(0.0));
    }
    if let Some((_, end)) = told {
        active = active.min((end - begin).max(0.0));
    }
    Some((begin, dur, active))
}

/// How far through one run an animation is at a time, from 0 to 1, if it has any effect then.
fn progress(dom: &Dom, n: NodeId, e: &Element, now: f64) -> Option<f64> {
    let (begin, dur, active) = timing(dom, n, 0)?;
    let t = now - begin;
    if t < 0.0 {
        return None;
    }
    if t >= active {
        // Over: it leaves its last value behind only if told to.
        if e.attr("fill").map(str::trim) != Some("freeze") {
            return None;
        }
        let runs = active / dur;
        return Some(if runs.fract() == 0.0 || !runs.is_finite() { 1.0 } else { runs.fract() });
    }
    Some(if dur.is_finite() { (t % dur) / dur } else { 0.0 })
}

/// The numbers in a text and what stands between them.
fn parts(s: &str) -> (Vec<f64>, Vec<&str>) {
    let b = s.as_bytes();
    let (mut nums, mut texts) = (Vec::new(), Vec::new());
    let (mut i, mut from) = (0, 0);
    while i < b.len() {
        let digit = |k: usize| b.get(k).is_some_and(|c| c.is_ascii_digit());
        let starts = digit(i) || (b[i] == b'.' && digit(i + 1)) || ((b[i] == b'-' || b[i] == b'+') && (digit(i + 1) || (b.get(i + 1) == Some(&b'.') && digit(i + 2))));
        // A digit of a colour written with a hash (the 6 of `#f60`) is no number.
        let hashed = starts && {
            let mut k = i;
            while k > 0 && b[k - 1].is_ascii_alphanumeric() {
                k -= 1;
            }
            k > 0 && b[k - 1] == b'#'
        };
        if !starts || hashed {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while digit(i) {
            i += 1;
        }
        if b.get(i) == Some(&b'.') {
            i += 1;
            while digit(i) {
                i += 1;
            }
        }
        if matches!(b.get(i), Some(b'e' | b'E')) && (digit(i + 1) || (matches!(b.get(i + 1), Some(b'-' | b'+')) && digit(i + 2))) {
            i += 2;
            while digit(i) {
                i += 1;
            }
        }
        match s[start..i].parse::<f64>() {
            Ok(v) => {
                texts.push(&s[from..start]);
                nums.push(v);
                from = i;
            }
            Err(_) => {}
        }
    }
    texts.push(&s[from..]);
    (nums, texts)
}

fn number(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".to_string() } else { s.to_string() }
}

fn colour(s: &str) -> Option<crate::css::Color> {
    let toks = crate::css::tokenize(s.trim());
    if toks.len() != 1 {
        return None;
    }
    crate::css::parse_color(&toks[0]).flatten()
}

/// A path between two others, if they have the same steps.
pub fn mix_paths(a: &str, b: &str, t: f32) -> Option<String> {
    let steps = |s: &str| s.chars().filter(|c| c.is_ascii_alphabetic() && *c != 'e').collect::<String>();
    (parts(a).0.len() == parts(b).0.len() && steps(a) == steps(b)).then(|| mix(a, b, t as f64))
}

/// What lies between two values, a share `t` of the way from the first to the second.
fn mix(a: &str, b: &str, t: f64) -> String {
    let (na, ta) = parts(a);
    let (nb, tb) = parts(b);
    let plain = |t: &str| t.chars().filter(|c| !c.is_whitespace() && *c != ',').collect::<String>();
    if !na.is_empty() && na.len() == nb.len() && ta.iter().zip(&tb).all(|(x, y)| plain(x) == plain(y)) {
        let mut out = String::new();
        for (i, text) in tb.iter().enumerate() {
            // Two numbers must not run together.
            out.push_str(if text.is_empty() && i > 0 && i < nb.len() { " " } else { text });
            if i < nb.len() {
                out.push_str(&number(na[i] + (nb[i] - na[i]) * t));
            }
        }
        return out;
    }
    if let (Some(x), Some(y)) = (colour(a), colour(b)) {
        let ch = |p: u8, q: u8| (p as f64 + (q as f64 - p as f64) * t).round();
        return format!("rgba({}, {}, {}, {})", ch(x.r, y.r), ch(x.g, y.g), ch(x.b, y.b), number((x.a as f64 + (y.a as f64 - x.a as f64) * t) / 255.0));
    }
    if t < 0.5 { a } else { b }.to_string()
}

/// One value and another added up, number by number.
fn sum(a: &str, b: &str) -> String {
    let (na, _) = parts(a);
    let (nb, tb) = parts(b);
    if na.len() != nb.len() || na.is_empty() {
        return b.to_string();
    }
    let mut out = String::new();
    for (i, text) in tb.iter().enumerate() {
        out.push_str(if text.is_empty() && i > 0 && i < nb.len() { " " } else { text });
        if i < nb.len() {
            out.push_str(&number(na[i] + nb[i]));
        }
    }
    out
}

/// How far along a curve from (0,0) to (1,1) with these control points is its point at `x`.
fn eased(k: &[f64], x: f64) -> f64 {
    let at = |t: f64, p1: f64, p2: f64| 3.0 * (1.0 - t) * (1.0 - t) * t * p1 + 3.0 * (1.0 - t) * t * t * p2 + t * t * t;
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if at(mid, k[0], k[2]) < x { lo = mid } else { hi = mid }
    }
    at((lo + hi) / 2.0, k[1], k[3])
}

/// What an attribute is when it has no value written.
fn unsaid(name: &str) -> Option<&'static str> {
    Some(match name {
        "opacity" | "fill-opacity" | "stroke-opacity" | "stop-opacity" | "flood-opacity" | "stroke-width" => "1",
        "x" | "y" | "cx" | "cy" | "r" | "rx" | "ry" | "width" | "height" | "x1" | "y1" | "x2" | "y2" | "stroke-dashoffset" | "offset" | "dx" | "dy" => "0",
        _ => return None,
    })
}

/// The value an animation gives its attribute when it is `p` of the way through a run.
fn value(e: &Element, name: &str, base: Option<&str>, p: f64) -> Option<String> {
    let base = base.or_else(|| unsaid(name));
    if e.tag == "set" {
        return e.attr("to").map(str::to_string);
    }
    let values: Vec<Cow<str>> = match e.attr("values") {
        Some(v) => v.split(';').map(str::trim).filter(|v| !v.is_empty()).map(Cow::Borrowed).collect(),
        None => match (e.attr("from"), e.attr("to"), e.attr("by")) {
            (Some(f), Some(t), _) => vec![Cow::Borrowed(f), Cow::Borrowed(t)],
            (None, Some(t), _) => match base {
                Some(b) => vec![Cow::Borrowed(b), Cow::Borrowed(t)],
                None => vec![Cow::Borrowed(t)],
            },
            (Some(f), None, Some(b)) => vec![Cow::Borrowed(f), Cow::Owned(sum(f, b))],
            (None, None, Some(b)) => match base {
                Some(base) => vec![Cow::Borrowed(base), Cow::Owned(sum(base, b))],
                None => vec![Cow::Borrowed(b)],
            },
            _ => return None,
        },
    };
    let n = values.len();
    let got = match n {
        0 => return None,
        1 => values[0].to_string(),
        _ => {
            let times: Vec<f64> = e.attr("keyTimes").map_or(Vec::new(), |k| k.split(';').filter_map(|t| t.trim().parse().ok()).collect());
            let timed = times.len() == n && times[0] == 0.0 && times.windows(2).all(|w| w[0] <= w[1]);
            if e.attr("calcMode").map(str::trim) == Some("discrete") {
                let i = if timed { times.iter().rposition(|t| *t <= p).unwrap_or(0) } else { ((p * n as f64) as usize).min(n - 1) };
                values[i].to_string()
            } else {
                let (i, mut t) = if timed {
                    let i = times.iter().rposition(|t| *t <= p).unwrap_or(0).min(n - 2);
                    let span = times[i + 1] - times[i];
                    (i, if span > 0.0 { ((p - times[i]) / span).clamp(0.0, 1.0) } else { 1.0 })
                } else {
                    let at = p * (n - 1) as f64;
                    let i = (at as usize).min(n - 2);
                    (i, at - i as f64)
                };
                if e.attr("calcMode").map(str::trim) == Some("spline") {
                    let splines: Vec<Vec<f64>> = e.attr("keySplines").map_or(Vec::new(), |k| k.split(';').map(|s| s.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|v| v.parse().ok()).collect()).collect());
                    if let Some(k) = splines.get(i).filter(|k| k.len() == 4) {
                        t = eased(k, t);
                    }
                }
                mix(&values[i], &values[i + 1], t)
            }
        }
    };
    Some(match (e.attr("additive").map(str::trim), base) {
        (Some("sum"), Some(b)) if e.tag == "animate" => sum(b, &got),
        _ => got,
    })
}

/// The animation elements of the document, by the element each works on.
fn index(dom: &Dom) -> HashMap<NodeId, Vec<NodeId>> {
    let mut out: HashMap<NodeId, Vec<NodeId>> = HashMap::default();
    for (n, node) in dom.nodes.iter().enumerate() {
        let NodeData::Element(e) = &node.data else { continue };
        if !(e.ns.is_some() && moves(&e.tag) && is_svg(e)) {
            continue;
        }
        if let Some(t) = target(dom, n, e) {
            out.entry(t).or_default().push(n);
        }
    }
    out
}

/// The animations at work on an element, if the drawing is one that moves.
fn at_work(cx: &mut Cx, node: NodeId) -> Option<Rc<[NodeId]>> {
    cx.now?;
    if cx.anims.is_none() {
        cx.anims = Some(Rc::new(index(cx.dom).into_iter().map(|(k, v)| (k, Rc::from(v))).collect()));
    }
    cx.anims.as_ref()?.get(&node).cloned()
}

/// An attribute as it is at this moment: what an animation makes of it, or else what is written.
pub(crate) fn attr<'a>(cx: &mut Cx, node: NodeId, e: &'a Element, name: &str) -> Option<Cow<'a, str>> {
    let base = e.attr(name);
    let Some(list) = at_work(cx, node) else { return base.map(Cow::Borrowed) };
    let (dom, now) = (cx.dom, cx.now.unwrap_or(0.0));
    let mut got: Option<String> = None;
    for &a in list.iter() {
        let Some(ae) = dom.element(a) else { continue };
        let Some(p) = progress(dom, a, ae, now) else { continue };
        if name == "transform" {
            if ae.tag != "animateTransform" {
                continue;
            }
            let kind = ae.attr("type").map_or("translate", str::trim);
            let Some(v) = value(ae, name, None, p) else { continue };
            let step = format!("{kind}({v})");
            // Added to what is there, or put in its place.
            got = Some(match (ae.attr("additive").map(str::trim), got.as_deref().or(base)) {
                (Some("sum"), Some(before)) => format!("{before} {step}"),
                _ => step,
            });
        } else if matches!(ae.tag.as_str(), "animate" | "set") && ae.attr("attributeName").map(str::trim) == Some(name) {
            if let Some(v) = value(ae, name, got.as_deref().or(base), p) {
                got = Some(v);
            }
        }
    }
    got.map(Cow::Owned).or(base.map(Cow::Borrowed))
}

/// The style an element has while animations change what its attributes say of it.
pub(crate) fn styled(cx: &mut Cx, node: NodeId, e: &Element, parent: &Style) -> Option<Rc<Style>> {
    let list = at_work(cx, node)?;
    let (dom, now) = (cx.dom, cx.now.unwrap_or(0.0));
    let mut more: Vec<(Prop, Val)> = Vec::new();
    for &a in list.iter() {
        let Some(ae) = dom.element(a).filter(|ae| matches!(ae.tag.as_str(), "animate" | "set")) else { continue };
        let Some(name) = ae.attr("attributeName").map(str::trim) else { continue };
        let Some(p) = progress(dom, a, ae, now) else { continue };
        if let Some(v) = value(ae, name, e.attr(name), p) {
            crate::svgcss::hint(name, &v, &mut more);
        }
    }
    if more.is_empty() {
        return None;
    }
    cx.styles.restyled_with(node, parent, &more).map(Rc::new)
}

/// Where `<animateMotion>` has moved an element to.
pub(crate) fn motion(cx: &mut Cx, node: NodeId) -> Mat {
    let Some(list) = at_work(cx, node) else { return Mat::ID };
    let (dom, now) = (cx.dom, cx.now.unwrap_or(0.0));
    let mut m = Mat::ID;
    for &a in list.iter() {
        let Some(ae) = dom.element(a).filter(|ae| ae.tag == "animateMotion") else { continue };
        let Some(p) = progress(dom, a, ae, now) else { continue };
        // Along a path: its own, or one that an `<mpath>` inside it names.
        let named = dom.nodes[a].children.iter().filter_map(|&c| dom.element(c)).find(|c| c.tag == "mpath").and_then(|mp| local(href(mp))).and_then(|id| find_id(dom, id)).and_then(|n| dom.element(n)).and_then(|pe| pe.attr("d"));
        let (at, angle) = match named.or(ae.attr("path")) {
            Some(d) => {
                let line = flatten(&segments(d), 4.0);
                let Some(found) = point_at(&line, crate::vector::length(&line) * p as f32) else { continue };
                found
            }
            None => {
                let Some(v) = value(ae, "", Some("0,0"), p) else { continue };
                let n = crate::vector::numbers(&v);
                ((n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0)), 0.0)
            }
        };
        let turn = match ae.attr("rotate").map(str::trim) {
            Some("auto") => angle,
            Some("auto-reverse") => angle + std::f32::consts::PI,
            Some(v) => v.parse::<f32>().map_or(0.0, f32::to_radians),
            None => 0.0,
        };
        m = Mat::shift(at.0, at.1).then(&crate::svg::rotation(turn));
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_values_are_read() {
        // SMIL 3, 5.4.1: clock values.
        assert_eq!([clock("2s"), clock("500ms"), clock("1.5"), clock("01:30"), clock("2min"), clock("-0.5s"), clock("click")], [Some(2.0), Some(0.5), Some(1.5), Some(90.0), Some(120.0), Some(-0.5), None]);
        // SVG Animations 2, 2.10: values between two others, for numbers, lists, paths and colours.
        assert_eq!(mix("0", "10", 0.25), "2.5");
        assert_eq!(mix("0 50 50", "360 50 50", 0.5), "180 50 50");
        assert_eq!(mix("M0,0 L10,0", "M0,10 L10-20", 0.5), "M0,5 L10 -10");
        assert_eq!(mix("10px", "20px", 0.5), "15px");
        assert_eq!(mix("#f00", "blue", 0.5), "rgba(128, 0, 128, 1)");
        assert_eq!(mix("hidden", "visible", 0.75), "visible");
        assert_eq!(sum("10 20", "5 -5"), "15 15");
    }

    /// A drawing 200 by 200 at the corner of the page, at a moment in seconds.
    fn at(seconds: f64, body: &str) -> crate::paint::shots::Shot {
        CLOCK.set(seconds * 1000.0);
        crate::paint::shots::shot(&format!("<svg width=200 height=200>{body}</svg>"))
    }

    #[test]
    fn attributes_move_by_the_clock() {
        use crate::paint::shots::*;
        // SVG Animations 2, 2.9: from one value to another over the duration, and then as told by `fill`.
        let slide = "<rect width=20 height=20 fill='#f00'><animate attributeName=x from=0 to=100 dur=2s fill=freeze /></rect>";
        assert_eq!([0.0, 1.0, 5.0].map(|t| at(t, slide).bounds(RED).unwrap().0), [0, 50, 100]);
        let back = "<rect width=20 height=20 fill='#f00'><animate attributeName=x from=0 to=100 dur=2s /></rect>";
        assert_eq!([1.5, 5.0].map(|t| at(t, back).bounds(RED).unwrap().0), [75, 0]);
        // A list of values, over and over; and a time to begin.
        let swing = "<rect width=20 height=20 fill='#f00'><animate attributeName=y values='0;100;0' dur=2s repeatCount=indefinite begin=1s /></rect>";
        assert_eq!([0.5, 1.5, 2.0, 2.5, 3.5, 12.0].map(|t| at(t, swing).bounds(RED).unwrap().1), [0, 50, 100, 50, 50, 100]);
        // The times of the values may be given, and so may steps without anything between.
        let timed = "<rect width=20 height=20 fill='#f00'><animate attributeName=x values='0;100;180' keyTimes='0;.9;1' dur=10s /></rect>";
        assert_eq!([4.5, 9.5].map(|t| at(t, timed).bounds(RED).unwrap().0), [50, 140]);
        let steps = "<rect width=20 height=20 fill='#f00'><animate attributeName=x values='0;100' calcMode=discrete dur=2s /></rect>";
        assert_eq!([0.9, 1.1].map(|t| at(t, steps).bounds(RED).unwrap().0), [0, 100]);
        // The shape of a circle and of a path.
        let grow = "<circle cx=100 cy=100 r=10 fill='#f00'><animate attributeName=r by=40 dur=2s /></circle>";
        assert!(at(1.0, grow).bounds(RED).is_some_and(|b| (56..=60).contains(&b.2)));
        let morph = "<path d='M0,0 H20 V20 H0 Z' fill='#f00'><animate attributeName=d to='M0,0 H100 V20 H0 Z' dur=2s /></path>";
        assert_eq!(at(1.0, morph).bounds(RED), Some((0, 0, 60, 20)));
    }

    #[test]
    fn paint_and_place_move_by_the_clock() {
        use crate::paint::shots::*;
        // Properties are animated as the attributes that present them: colours, opacity and what is shown.
        let fade = "<rect width=50 height=50><animate attributeName=opacity from=1 to=0 dur=2s /></rect>";
        at(1.0, fade).near(2, &[(25, 25, (128, 128, 128))]);
        let dye = "<rect width=50 height=50 fill='#f00'><animate attributeName=fill to='#00f' dur=2s fill=freeze /></rect>";
        at(1.0, dye).near(2, &[(25, 25, (128, 0, 128))]);
        at(9.0, dye).is(&[(25, 25, BLUE)]);
        // `set` puts a value in place for as long as it is active; one animation may wait for another.
        let show = "<g fill='#f00'><rect width=50 height=50><set attributeName=fill to='#00f' begin=1s dur=1s id=a /></rect><rect x=100 width=50 height=50 visibility=hidden><set attributeName=visibility to=visible begin='a.end+1s' /></rect></g>";
        at(0.5, show).is(&[(25, 25, RED), (125, 25, WHITE)]);
        at(1.5, show).is(&[(25, 25, BLUE), (125, 25, WHITE)]);
        at(3.5, show).is(&[(25, 25, RED), (125, 25, RED)]);
        // What is inside inherits what is animated; and an animation may name its target.
        let group = "<g id=g><rect width=50 height=50 /></g><animate href='#g' attributeName=fill values='#f00;#f00' dur=1s repeatCount=indefinite />";
        at(7.3, group).is(&[(25, 25, RED)]);
        // 2.13: animateTransform takes the place of the transform, or is added to it.
        let shift = "<rect width=20 height=20 fill='#f00' transform='translate(0 100)'><animateTransform attributeName=transform type=translate from='0 0' to='100 50' dur=2s /></rect>";
        assert_eq!(at(1.0, shift).bounds(RED), Some((50, 25, 20, 20)));
        let turn = "<rect width=20 height=20 fill='#f00' transform='translate(100 100)'><animateTransform attributeName=transform type=rotate from=0 to=180 dur=2s additive=sum /></rect>";
        assert_eq!(at(1.0, turn).bounds(RED), Some((80, 100, 20, 20)));
        assert_eq!(at(3.0, turn).bounds(RED), Some((100, 100, 20, 20)));
        // 2.14: animateMotion carries a shape along a path, turned as the path runs if asked.
        let ride = "<rect width=20 height=10 fill='#f00'><animateMotion path='M0,0 H100 V100' dur=4s rotate=auto /></rect>";
        assert_eq!(at(1.0, ride).bounds(RED), Some((50, 0, 20, 10)));
        assert_eq!(at(3.0, ride).bounds(RED), Some((90, 50, 10, 20)));
        // An animation that waits for a click has not begun.
        assert_eq!(at(9.0, "<rect width=20 height=20 fill='#f00'><animate attributeName=x to=100 dur=1s begin=click fill=freeze /></rect>").bounds(RED), Some((0, 0, 20, 20)));
    }

    #[test]
    fn a_page_is_told_when_its_drawings_move() {
        let dom = crate::html::parse("<svg><rect><animate attributeName=x to=9 dur=2s begin=1s /></rect></svg>");
        LAST.set(f64::MIN);
        // Under way a frame is due, then not again at once; when all is over the page is left alone.
        assert_eq!(frame(&dom, 500.0).map(|f| f.0), Some(true));
        assert_eq!(frame(&dom, 510.0).map(|f| f.0), Some(false));
        assert_eq!(frame(&dom, 2000.0).map(|f| f.0), Some(true));
        assert_eq!(frame(&dom, 3100.0).map(|f| f.0), Some(true));
        assert!(frame(&dom, 4000.0).is_none());
        assert!(frame(&crate::html::parse("<svg><rect/></svg>"), 0.0).is_none());
        assert!(frame(&crate::html::parse("<svg><rect><animate attributeName=x to=9 dur=2s repeatCount=indefinite /></rect></svg>"), 1e9).is_some());
    }
}
