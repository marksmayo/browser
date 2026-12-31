//! Transitions and `@keyframes` animations: how they are written, and what an element looks like
//! at a moment in time.

use crate::css::{ident, longhands, parse_declarations, BorderStyle, Color, Decl, Prop, Tok, Visibility};
use crate::dom::NodeId;
use crate::effects::{mul, Backgrounds, BgSize, Effects, Filter, Matrix, Step, IDENTITY};
use crate::style::{copy_prop, LineH, ShadowC, Size, Style};
use crate::map::HashMap;
use std::rc::Rc;

/// How progress runs between two values.
#[derive(Clone, Debug, PartialEq)]
pub enum Ease {
    Linear,
    Cubic(f32, f32, f32, f32),
    /// Number of steps, and whether there is a jump at the start and at the end.
    Steps(f32, bool, bool),
    /// `linear()`: points of output against input.
    Points(Vec<(f32, f32)>),
}

pub const EASE: Ease = Ease::Cubic(0.25, 0.1, 0.25, 1.0);

impl Ease {
    pub fn at(&self, t: f32) -> f32 {
        match self {
            Ease::Linear => t,
            Ease::Cubic(x1, y1, x2, y2) => {
                let curve = |a: f32, b: f32, s: f32| ((1.0 - 3.0 * b + 3.0 * a) * s + (3.0 * b - 6.0 * a)) * s * s + 3.0 * a * s;
                if t <= 0.0 || t >= 1.0 {
                    return t.clamp(0.0, 1.0);
                }
                // The point of the curve above `t`, by halving: x only ever grows along the curve.
                let (mut lo, mut hi) = (0.0f32, 1.0f32);
                for _ in 0..20 {
                    let mid = (lo + hi) / 2.0;
                    if curve(*x1, *x2, mid) < t { lo = mid } else { hi = mid }
                }
                curve(*y1, *y2, (lo + hi) / 2.0)
            }
            Ease::Steps(n, start, end) => {
                let step = ((t * n).floor() + if *start { 1.0 } else { 0.0 }).max(0.0);
                let jumps = n - 1.0 + *start as u8 as f32 + *end as u8 as f32;
                (step / jumps.max(1.0)).min(1.0)
            }
            Ease::Points(p) => {
                let i = p.iter().rposition(|q| q.0 <= t).unwrap_or(0).min(p.len().saturating_sub(2));
                let ((x0, y0), (x1, y1)) = (p[i], p[i + 1]);
                if x1 <= x0 { y1 } else { y0 + (y1 - y0) * (t - x0) / (x1 - x0) }
            }
        }
    }

    pub fn parse(t: &Tok) -> Option<Ease> {
        if let Tok::Function(f, args) = t {
            let a: Vec<&Tok> = args.iter().filter(|t| !matches!(t, Tok::Ws | Tok::Comma)).collect();
            let num = |i: usize| if let Some(Tok::Num(n, _)) = a.get(i) { Some(*n) } else { None };
            return match f.to_ascii_lowercase().as_str() {
                "cubic-bezier" if a.len() == 4 => {
                    // Time only goes forwards: the curve's control points lie between its ends.
                    let x = |i: usize| num(i).filter(|x| (0.0..=1.0).contains(x));
                    Some(Ease::Cubic(x(0)?, num(1)?, x(2)?, num(3)?))
                }
                "steps" if a.len() <= 2 => {
                    let n = num(0).filter(|n| *n >= 1.0 && n.fract() == 0.0)?;
                    let (start, end) = match a.get(1).map(|t| ident(t).unwrap_or_default()).as_deref() {
                        Some("start" | "jump-start") => (true, false),
                        Some("jump-both") => (true, true),
                        // With no jump at either end, one step would be no change at all.
                        Some("jump-none") if n >= 2.0 => (false, false),
                        Some("end" | "jump-end") | None => (false, true),
                        _ => return None,
                    };
                    Some(Ease::Steps(n, start, end))
                }
                "linear" => {
                    let mut pts: Vec<(Option<f32>, f32)> = Vec::new();
                    for part in args.split(|t| matches!(t, Tok::Comma)) {
                        let mut y = None;
                        let mut xs = Vec::new();
                        for t in part {
                            match t {
                                Tok::Num(n, _) => y = Some(*n),
                                Tok::Pct(p) => xs.push(p / 100.0),
                                _ => {}
                            }
                        }
                        let y = y?;
                        if xs.is_empty() { pts.push((None, y)) } else { pts.extend(xs.into_iter().map(|x| (Some(x), y))) }
                    }
                    let n = pts.len();
                    if n < 2 {
                        return None;
                    }
                    pts[0].0.get_or_insert(0.0);
                    pts[n - 1].0.get_or_insert(1.0);
                    for i in 1..n {
                        if pts[i].0.is_none() {
                            let j = (i..n).find(|&j| pts[j].0.is_some())?;
                            let (a, b) = (pts[i - 1].0?, pts[j].0?);
                            pts[i].0 = Some(a + (b - a) / (j - i + 1) as f32);
                        }
                    }
                    Some(Ease::Points(pts.into_iter().map(|p| (p.0.unwrap_or(0.0), p.1)).collect()))
                }
                _ => None,
            };
        }
        Some(match ident(t)?.as_str() {
            "ease" => EASE,
            "linear" => Ease::Linear,
            "ease-in" => Ease::Cubic(0.42, 0.0, 1.0, 1.0),
            "ease-out" => Ease::Cubic(0.0, 0.0, 0.58, 1.0),
            "ease-in-out" => Ease::Cubic(0.42, 0.0, 0.58, 1.0),
            "step-start" => Ease::Steps(1.0, true, false),
            "step-end" => Ease::Steps(1.0, false, true),
            _ => return None,
        })
    }
}

/// What a transition is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Which {
    All,
    None,
    /// The name as written, and the properties it stands for.
    Props(Rc<str>, Vec<Prop>),
}

/// The `transition-*` and `animation-*` properties of an element. Each list is repeated to the
/// length of the first of its kind. Times are in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub which: Vec<Which>,
    pub t_time: Vec<f32>,
    pub t_ease: Vec<Ease>,
    pub t_delay: Vec<f32>,
    pub names: Vec<Option<Rc<str>>>,
    pub time: Vec<f32>,
    pub ease: Vec<Ease>,
    pub delay: Vec<f32>,
    pub count: Vec<f32>,
    /// 0 normal, 1 reverse, 2 alternate, 3 alternate-reverse.
    pub direction: Vec<u8>,
    /// 1 forwards, 2 backwards, 3 both.
    pub fill: Vec<u8>,
    pub paused: Vec<bool>,
}

impl Spec {
    pub fn none() -> Spec {
        Spec {
            which: vec![Which::All],
            t_time: vec![0.0],
            t_ease: vec![EASE],
            t_delay: vec![0.0],
            names: vec![None],
            time: vec![0.0],
            ease: vec![EASE],
            delay: vec![0.0],
            count: vec![1.0],
            direction: vec![0],
            fill: vec![0],
            paused: vec![false],
        }
    }

    /// Can anything move at all?
    pub fn any(&self) -> bool {
        self.moves() || self.names.iter().any(|n| n.is_some())
    }

    /// Do changes to the element take time?
    pub fn moves(&self) -> bool {
        self.t_time.iter().any(|t| *t > 0.0) || self.t_delay.iter().any(|t| *t > 0.0)
    }

    /// The time, easing and delay of the transition for a property.
    fn transition(&self, p: Prop) -> Option<(f32, &Ease, f32)> {
        let i = self.which.iter().rposition(|w| match w {
            Which::All => true,
            Which::None => false,
            Which::Props(_, l) => l.contains(&p),
        })?;
        let (time, delay) = (self.t_time[i % self.t_time.len()], self.t_delay[i % self.t_delay.len()]);
        (time.max(0.0) + delay > 0.0).then(|| (time.max(0.0), &self.t_ease[i % self.t_ease.len()], delay))
    }

    /// Take one longhand from another spec.
    pub fn copy(&mut self, from: &Spec, p: Prop) {
        match p {
            Prop::TransitionProperty => self.which = from.which.clone(),
            Prop::TransitionDuration => self.t_time = from.t_time.clone(),
            Prop::TransitionTiming => self.t_ease = from.t_ease.clone(),
            Prop::TransitionDelay => self.t_delay = from.t_delay.clone(),
            Prop::AnimationName => self.names = from.names.clone(),
            Prop::AnimationDuration => self.time = from.time.clone(),
            Prop::AnimationTiming => self.ease = from.ease.clone(),
            Prop::AnimationDelay => self.delay = from.delay.clone(),
            Prop::AnimationCount => self.count = from.count.clone(),
            Prop::AnimationDirection => self.direction = from.direction.clone(),
            Prop::AnimationFill => self.fill = from.fill.clone(),
            Prop::AnimationPlay => self.paused = from.paused.clone(),
            _ => {}
        }
    }
}

pub const TRANSITION: [Prop; 4] = [Prop::TransitionProperty, Prop::TransitionDuration, Prop::TransitionTiming, Prop::TransitionDelay];
pub const ANIMATION: [Prop; 8] = [
    Prop::AnimationName, Prop::AnimationDuration, Prop::AnimationTiming, Prop::AnimationDelay,
    Prop::AnimationCount, Prop::AnimationDirection, Prop::AnimationFill, Prop::AnimationPlay,
];

fn time(t: &Tok) -> Option<f32> {
    match t {
        Tok::Dim(n, u) if u.eq_ignore_ascii_case("s") => Some(n * 1000.0),
        Tok::Dim(n, u) if u.eq_ignore_ascii_case("ms") => Some(*n),
        Tok::Num(n, _) if *n == 0.0 => Some(0.0),
        _ => None,
    }
}

fn which(t: &Tok) -> Option<Which> {
    let name = match t {
        Tok::Ident(n) => n.to_ascii_lowercase(),
        _ => return None,
    };
    Some(match name.as_str() {
        "all" => Which::All,
        "none" => Which::None,
        "background" => Which::Props(name.as_str().into(), vec![Prop::BackgroundColor, Prop::BackgroundPosition, Prop::BackgroundSize]),
        "inset" => Which::Props(name.as_str().into(), vec![Prop::Top, Prop::Right, Prop::Bottom, Prop::Left]),
        "-webkit-transform" => Which::Props("transform".into(), vec![Prop::Transform]),
        "border-spacing" => Which::Props(name.as_str().into(), vec![Prop::BorderSpacing]),
        // A property we do not know has nothing to change.
        _ => Which::Props(name.as_str().into(), longhands(&name).unwrap_or_default()),
    })
}

fn count(t: &Tok) -> Option<f32> {
    match t {
        Tok::Num(n, _) if *n >= 0.0 => Some(*n),
        Tok::Ident(i) if i.eq_ignore_ascii_case("infinite") => Some(f32::INFINITY),
        _ => None,
    }
}

fn direction(k: &str) -> Option<u8> {
    ["normal", "reverse", "alternate", "alternate-reverse"].iter().position(|d| *d == k).map(|i| i as u8)
}

fn fill(k: &str) -> Option<u8> {
    ["none", "forwards", "backwards", "both"].iter().position(|d| *d == k).map(|i| i as u8)
}

fn animation_name(t: &Tok) -> Option<Option<Rc<str>>> {
    match t {
        Tok::Ident(i) if i.eq_ignore_ascii_case("none") => Some(None),
        Tok::Ident(i) | Tok::Str(i) => Some(Some(i.as_str().into())),
        _ => None,
    }
}

/// Parse one of the `transition` or `animation` properties. The result carries the values of the
/// longhands it sets; `props` says which.
pub fn parse(name: &str, raw: &[Tok]) -> Option<(Vec<Prop>, Spec)> {
    let parts: Vec<Vec<&Tok>> = raw.split(|t| matches!(t, Tok::Comma)).map(|p| p.iter().filter(|t| !matches!(t, Tok::Ws)).collect()).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    fn each<T>(parts: &[Vec<&Tok>], f: impl Fn(&Tok) -> Option<T>) -> Option<Vec<T>> {
        parts.iter().map(|p| if p.len() == 1 { f(p[0]) } else { None }).collect()
    }
    let mut s = Spec::none();
    let prop = match name {
        "transition" => {
            (s.which, s.t_time, s.t_ease, s.t_delay) = (vec![], vec![], vec![], vec![]);
            for p in &parts {
                let (mut w, mut times, mut e) = (None, Vec::new(), None);
                for t in p {
                    if let Some(x) = time(t) {
                        times.push(x);
                    } else if let (Some(x), None) = (Ease::parse(t), &e) {
                        e = Some(x);
                    } else if matches!(ident(t).as_deref(), Some("allow-discrete" | "normal")) {
                    } else if w.is_none() {
                        w = Some(which(t)?);
                    } else {
                        return None;
                    }
                }
                s.which.push(w.unwrap_or(Which::All));
                s.t_time.push(times.first().copied().unwrap_or(0.0));
                s.t_delay.push(times.get(1).copied().unwrap_or(0.0));
                s.t_ease.push(e.unwrap_or(EASE));
            }
            return Some((TRANSITION.to_vec(), s));
        }
        "animation" => {
            (s.names, s.time, s.ease, s.delay) = (vec![], vec![], vec![], vec![]);
            (s.count, s.direction, s.fill, s.paused) = (vec![], vec![], vec![], vec![]);
            for p in &parts {
                let (mut n, mut times, mut e, mut c, mut d, mut f, mut run) = (None, Vec::new(), None, None, None, None, None);
                for t in p {
                    let k = ident(t).unwrap_or_default();
                    if let Some(x) = time(t).filter(|_| !matches!(t, Tok::Num(..))) {
                        times.push(x);
                    } else if let (Some(x), None) = (Ease::parse(t), &e) {
                        e = Some(x);
                    } else if let (Some(x), None) = (count(t), c) {
                        c = Some(x);
                    } else if let (Some(x), None) = (direction(&k), d) {
                        d = Some(x);
                    } else if let (Some(x), None) = (fill(&k), f) {
                        f = Some(x);
                    } else if let (true, None) = (k == "running" || k == "paused", run) {
                        run = Some(k == "paused");
                    } else if n.is_none() {
                        n = Some(animation_name(t)?);
                    } else {
                        return None;
                    }
                }
                s.names.push(n.flatten());
                s.time.push(times.first().copied().unwrap_or(0.0));
                s.delay.push(times.get(1).copied().unwrap_or(0.0));
                s.ease.push(e.unwrap_or(EASE));
                s.count.push(c.unwrap_or(1.0));
                s.direction.push(d.unwrap_or(0));
                s.fill.push(f.unwrap_or(0));
                s.paused.push(run.unwrap_or(false));
            }
            return Some((ANIMATION.to_vec(), s));
        }
        "transition-property" => {
            s.which = each(&parts, which)?;
            Prop::TransitionProperty
        }
        "transition-duration" => {
            s.t_time = each(&parts, time)?;
            Prop::TransitionDuration
        }
        "transition-delay" => {
            s.t_delay = each(&parts, time)?;
            Prop::TransitionDelay
        }
        "transition-timing-function" => {
            s.t_ease = each(&parts, Ease::parse)?;
            Prop::TransitionTiming
        }
        "animation-name" => {
            s.names = each(&parts, animation_name)?;
            Prop::AnimationName
        }
        "animation-duration" => {
            s.time = each(&parts, |t| if ident(t).as_deref() == Some("auto") { Some(0.0) } else { time(t) })?;
            Prop::AnimationDuration
        }
        "animation-delay" => {
            s.delay = each(&parts, time)?;
            Prop::AnimationDelay
        }
        "animation-timing-function" => {
            s.ease = each(&parts, Ease::parse)?;
            Prop::AnimationTiming
        }
        "animation-iteration-count" => {
            s.count = each(&parts, count)?;
            Prop::AnimationCount
        }
        "animation-direction" => {
            s.direction = each(&parts, |t| direction(&ident(t)?))?;
            Prop::AnimationDirection
        }
        "animation-fill-mode" => {
            s.fill = each(&parts, |t| fill(&ident(t)?))?;
            Prop::AnimationFill
        }
        "animation-play-state" => {
            s.paused = each(&parts, |t| match ident(t)?.as_str() {
                "running" => Some(false),
                "paused" => Some(true),
                _ => None,
            })?;
            Prop::AnimationPlay
        }
        _ => return None,
    };
    Some((vec![prop], s))
}

/// The rules of an `@keyframes`: when (0 to 1), what, and how to go on from there.
#[derive(Debug, Default)]
pub struct Keyframes {
    pub frames: Vec<(f32, Vec<Decl>, Option<Ease>)>,
}

pub fn parse_keyframes(body: &[Tok]) -> Keyframes {
    let mut out = Keyframes::default();
    let mut from = 0;
    for (i, t) in body.iter().enumerate() {
        let Tok::Curly(inner) = t else { continue };
        let decls: Vec<Decl> = parse_declarations(inner).into_iter().filter(|d| !d.2).collect();
        let ease = decls.iter().rev().find_map(|d| if let (Prop::AnimationTiming, crate::css::Val::Anim(s)) = (d.0, &d.1) { s.ease.first().cloned() } else { None });
        let decls: Vec<Decl> = decls.into_iter().filter(|d| !ANIMATION.contains(&d.0) && !TRANSITION.contains(&d.0)).collect();
        for at in &body[from..i] {
            let at = match at {
                Tok::Pct(p) if (0.0..=100.0).contains(p) => p / 100.0,
                Tok::Ident(k) if k.eq_ignore_ascii_case("from") => 0.0,
                Tok::Ident(k) if k.eq_ignore_ascii_case("to") => 1.0,
                _ => continue,
            };
            out.frames.push((at, decls.clone(), ease.clone()));
        }
        from = i + 1;
    }
    out.frames.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

// ───────────────────────────── between two values ─────────────────────────────

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix_size(a: Size, b: Size, t: f32) -> Option<Size> {
    let parts = |s: Size| match s {
        Size::Px(v) => Some((v, 0.0)),
        Size::Pct(p) => Some((0.0, p)),
        Size::Calc(v, p) => Some((v, p)),
        Size::Auto => None,
    };
    let ((ax, ap), (bx, bp)) = (parts(a)?, parts(b)?);
    Some(match (mix(ax, bx, t), mix(ap, bp, t)) {
        (x, 0.0) => Size::Px(x),
        (x, p) if ax == 0.0 && bx == 0.0 && x == 0.0 => Size::Pct(p),
        (x, p) => Size::Calc(x, p),
    })
}

pub fn mix_color(a: Color, b: Color, t: f32) -> Color {
    let (aa, ba) = (a.a as f32, b.a as f32);
    let alpha = mix(aa, ba, t).clamp(0.0, 255.0);
    if alpha <= 0.0 {
        return Color { a: 0, ..b };
    }
    let ch = |x: u8, y: u8| (mix(x as f32 * aa, y as f32 * ba, t) / alpha).round().clamp(0.0, 255.0) as u8;
    Color { r: ch(a.r, b.r), g: ch(a.g, b.g), b: ch(a.b, b.b), a: alpha.round() as u8 }
}

/// A matrix as a move, a turn, a stretch and a slant, so that turning goes round rather than through.
fn split(m: &Matrix) -> [f32; 6] {
    let [a, b, c, d, e, f] = *m;
    let sx = a.hypot(b);
    let (ca, cb) = if sx > 1e-6 { (a / sx, b / sx) } else { (1.0, 0.0) };
    let skew = ca * c + cb * d;
    let sy = ca * d - cb * c;
    [e, f, cb.atan2(ca), sx, sy, if sy.abs() > 1e-6 { skew / sy } else { 0.0 }]
}

fn join(p: &[f32; 6]) -> Matrix {
    let (s, c) = p[2].sin_cos();
    mul(&mul(&[1.0, 0.0, 0.0, 1.0, p[0], p[1]], &[c, s, -s, c, 0.0, 0.0]), &mul(&[1.0, 0.0, p[5], 1.0, 0.0, 0.0], &[p[3], 0.0, 0.0, p[4], 0.0, 0.0]))
}

fn mix_steps(a: &[Step<Size>], b: &[Step<Size>], t: f32) -> Option<Vec<Step<Size>>> {
    // `none` is as long a list as it needs to be, of functions that do nothing.
    let still = |l: &[Step<Size>]| l.iter().map(|s| match s {
        Step::Move(..) => Step::Move(Size::Px(0.0), Size::Px(0.0)),
        Step::Matrix(_) => Step::Matrix(IDENTITY),
        Step::Rotate(_) => Step::Rotate(0.0),
        Step::Scale(..) => Step::Scale(1.0, 1.0),
        Step::Skew(..) => Step::Skew(0.0, 0.0),
    }).collect::<Vec<_>>();
    let (mut a, mut b) = (a.to_vec(), b.to_vec());
    if a.len() < b.len() {
        let more = still(&b[a.len()..]);
        a.extend(more);
    } else if b.len() < a.len() {
        let more = still(&a[b.len()..]);
        b.extend(more);
    }
    let pairs: Option<Vec<Step<Size>>> = a.iter().zip(&b).map(|(x, y)| Some(match (x, y) {
        (Step::Move(ax, ay), Step::Move(bx, by)) => Step::Move(mix_size(*ax, *bx, t)?, mix_size(*ay, *by, t)?),
        (Step::Rotate(p), Step::Rotate(q)) => Step::Rotate(mix(*p, *q, t)),
        (Step::Scale(ax, ay), Step::Scale(bx, by)) => Step::Scale(mix(*ax, *bx, t), mix(*ay, *by, t)),
        (Step::Skew(ax, ay), Step::Skew(bx, by)) => Step::Skew(mix(*ax, *bx, t), mix(*ay, *by, t)),
        (Step::Matrix(p), Step::Matrix(q)) => {
            let (p, mut q) = (split(p), split(q));
            // The short way round.
            if (q[2] - p[2]).abs() > std::f32::consts::PI {
                q[2] -= std::f32::consts::TAU * (q[2] - p[2]).signum();
            }
            Step::Matrix(join(&std::array::from_fn(|i| mix(p[i], q[i], t))))
        }
        _ => return None,
    })).collect();
    pairs.or_else(|| {
        // Lists that do not line up: as whole matrices, if no part depends on the size of the box.
        let whole = |l: &[Step<Size>]| l.iter().try_fold(IDENTITY, |m, s| {
            if let Step::Move(x, y) = s {
                if !matches!((x, y), (Size::Px(_), Size::Px(_))) {
                    return None;
                }
            }
            Some(mul(&m, &s.matrix(0.0, 0.0)))
        });
        mix_steps(&[Step::Matrix(whole(&a)?)], &[Step::Matrix(whole(&b)?)], t)
    })
}

fn mix_filters(a: &[Filter<f32>], b: &[Filter<f32>], t: f32) -> Option<Vec<Filter<f32>>> {
    const SAME: [[f32; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    let still = |f: &Filter<f32>| match f {
        Filter::Blur(_) => Filter::Blur(0.0),
        Filter::Colors(_) => Filter::Colors(SAME),
        Filter::Opacity(_) => Filter::Opacity(1.0),
        Filter::Shadow(..) => Filter::Shadow(0.0, 0.0, 0.0, Some(Color::TRANSPARENT)),
    };
    let n = a.len().max(b.len());
    (0..n).map(|i| {
        let x = a.get(i).copied().unwrap_or_else(|| still(&b[i]));
        let y = b.get(i).copied().unwrap_or_else(|| still(&a[i]));
        Some(match (x, y) {
            (Filter::Blur(p), Filter::Blur(q)) => Filter::Blur(mix(p, q, t).max(0.0)),
            (Filter::Opacity(p), Filter::Opacity(q)) => Filter::Opacity(mix(p, q, t).clamp(0.0, 1.0)),
            (Filter::Colors(p), Filter::Colors(q)) => Filter::Colors(std::array::from_fn(|i| std::array::from_fn(|j| mix(p[i][j], q[i][j], t)))),
            (Filter::Shadow(ax, ay, ab, ac), Filter::Shadow(bx, by, bb, bc)) => {
                Filter::Shadow(mix(ax, bx, t), mix(ay, by, t), mix(ab, bb, t).max(0.0), Some(mix_color(ac.unwrap_or(Color::BLACK), bc.unwrap_or(Color::BLACK), t)))
            }
            _ => return None,
        })
    }).collect()
}

fn mix_shadows(a: &[ShadowC], b: &[ShadowC], t: f32) -> Option<Rc<[ShadowC]>> {
    let n = a.len().max(b.len());
    (0..n).map(|i| {
        let none = |s: &ShadowC| ShadowC { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: Color::TRANSPARENT, inset: s.inset };
        let x = a.get(i).cloned().unwrap_or_else(|| none(&b[i]));
        let y = b.get(i).cloned().unwrap_or_else(|| none(&a[i]));
        (x.inset == y.inset).then(|| ShadowC {
            x: mix(x.x, y.x, t),
            y: mix(x.y, y.y, t),
            blur: mix(x.blur, y.blur, t).max(0.0),
            spread: mix(x.spread, y.spread, t),
            color: mix_color(x.color, y.color, t),
            inset: x.inset,
        })
    }).collect::<Option<Vec<_>>>().map(Rc::from)
}

/// Set property `p` of `out` to what lies `t` of the way from `a` to `b`. Answers false, and
/// changes nothing, if the two cannot be blended.
fn blend(out: &mut Style, a: &Style, b: &Style, p: Prop, t: f32) -> bool {
    use Prop::*;
    let fx = |out: &mut Style, f: &dyn Fn(&mut Effects)| f(Rc::make_mut(&mut out.fx));
    macro_rules! size {
        ($($f:tt)+) => {
            match mix_size(a.$($f)+, b.$($f)+, t) {
                Some(v) => {
                    out.$($f)+ = v;
                    true
                }
                None => false,
            }
        };
    }
    macro_rules! num {
        ($($f:tt)+) => {{
            out.$($f)+ = mix(a.$($f)+, b.$($f)+, t);
            true
        }};
    }
    // Sizes that cannot be negative, whatever the easing overshoots to.
    macro_rules! length {
        ($($f:tt)+) => {{
            let ok = size!($($f)+);
            if let Size::Px(v) = out.$($f)+ {
                out.$($f)+ = Size::Px(v.max(0.0));
            }
            ok
        }};
    }
    match p {
        Width => length!(width),
        Height => length!(height),
        MinWidth => length!(min_width),
        MaxWidth => length!(max_width),
        MinHeight => length!(min_height),
        MaxHeight => length!(max_height),
        MarginTop => size!(margin[0]),
        MarginRight => size!(margin[1]),
        MarginBottom => size!(margin[2]),
        MarginLeft => size!(margin[3]),
        PaddingTop => length!(padding[0]),
        PaddingRight => length!(padding[1]),
        PaddingBottom => length!(padding[2]),
        PaddingLeft => length!(padding[3]),
        Top => size!(offset[0]),
        Right => size!(offset[1]),
        Bottom => size!(offset[2]),
        Left => size!(offset[3]),
        BorderTopWidth => num!(border_width[0]),
        BorderRightWidth => num!(border_width[1]),
        BorderBottomWidth => num!(border_width[2]),
        BorderLeftWidth => num!(border_width[3]),
        BorderTopColor | BorderRightColor | BorderBottomColor | BorderLeftColor => {
            let i = p as usize - BorderTopColor as usize;
            out.border_color[i] = Some(mix_color(a.bc(i), b.bc(i), t));
            true
        }
        BorderTopLeftRadius => length!(radius[0]),
        BorderTopRightRadius => length!(radius[1]),
        BorderBottomRightRadius => length!(radius[2]),
        BorderBottomLeftRadius => length!(radius[3]),
        Color => {
            out.color = mix_color(a.color, b.color, t);
            true
        }
        BackgroundColor => {
            out.background_color = mix_color(a.background_color, b.background_color, t);
            true
        }
        Fill => {
            out.fill = mix_color(a.fill, b.fill, t);
            true
        }
        Stroke => {
            out.stroke = mix_color(a.stroke, b.stroke, t);
            true
        }
        StrokeWidth => num!(stroke_width),
        OutlineWidth => num!(outline.0),
        OutlineOffset => num!(outline.3),
        OutlineColor => {
            out.outline.2 = Some(mix_color(a.outline.2.unwrap_or(a.color), b.outline.2.unwrap_or(b.color), t));
            true
        }
        Opacity => {
            out.opacity = mix(a.opacity, b.opacity, t).clamp(0.0, 1.0);
            true
        }
        FontSize => num!(font_size),
        FontWeight => {
            out.font_weight = mix(a.font_weight as f32, b.font_weight as f32, t).round().clamp(1.0, 1000.0) as u16;
            true
        }
        LineHeight => match (a.line_height, b.line_height) {
            (LineH::Px(x), LineH::Px(y)) => {
                out.line_height = LineH::Px(mix(x, y, t));
                true
            }
            (LineH::Number(x), LineH::Number(y)) => {
                out.line_height = LineH::Number(mix(x, y, t));
                true
            }
            _ => false,
        },
        LetterSpacing => num!(letter_spacing),
        WordSpacing => num!(word_spacing),
        TextIndent => size!(text_indent),
        FlexGrow => num!(flex_grow),
        FlexShrink => num!(flex_shrink),
        FlexBasis => length!(flex_basis),
        RowGap => length!(gap.0),
        ColumnGap => length!(gap.1),
        ZIndex => match (a.z_index, b.z_index) {
            (Some(x), Some(y)) => {
                out.z_index = Some(mix(x as f32, y as f32, t).round() as i32);
                true
            }
            _ => false,
        },
        Visibility => {
            // Something half way to being hidden can still be seen.
            let seen = if a.visibility == self::Visibility::Visible { t < 1.0 } else { t > 0.0 };
            out.visibility = if seen && (a.visibility == self::Visibility::Visible || b.visibility == self::Visibility::Visible) { self::Visibility::Visible } else if t < 1.0 { a.visibility } else { b.visibility };
            true
        }
        BoxShadow => mix_shadows(&a.box_shadow, &b.box_shadow, t).map(|s| out.box_shadow = s).is_some(),
        Transform => mix_steps(&a.fx.transform, &b.fx.transform, t).map(|v| fx(out, &|e| e.transform = v.clone())).is_some(),
        Translate => match (mix_size(a.fx.translate.0, b.fx.translate.0, t), mix_size(a.fx.translate.1, b.fx.translate.1, t)) {
            (Some(x), Some(y)) => {
                fx(out, &|e| e.translate = (x, y));
                true
            }
            _ => false,
        },
        Rotate => {
            fx(out, &|e| e.rotate = mix(a.fx.rotate, b.fx.rotate, t));
            true
        }
        Scale => {
            fx(out, &|e| e.scale = (mix(a.fx.scale.0, b.fx.scale.0, t), mix(a.fx.scale.1, b.fx.scale.1, t)));
            true
        }
        TransformOrigin => match (mix_size(a.fx.origin.0, b.fx.origin.0, t), mix_size(a.fx.origin.1, b.fx.origin.1, t)) {
            (Some(x), Some(y)) => {
                fx(out, &|e| e.origin = (x, y));
                true
            }
            _ => false,
        },
        Filter => mix_filters(&a.fx.filter, &b.fx.filter, t).map(|v| fx(out, &|e| e.filter = v.clone())).is_some(),
        BackdropFilter => mix_filters(&a.fx.backdrop, &b.fx.backdrop, t).map(|v| fx(out, &|e| e.backdrop = v.clone())).is_some(),
        BackgroundPosition if a.bg.positions.len() == b.bg.positions.len() => {
            let v: Option<Vec<_>> = a.bg.positions.iter().zip(&b.bg.positions).map(|(x, y)| Some((mix_size(x.0, y.0, t)?, mix_size(x.1, y.1, t)?))).collect();
            v.map(|v| background(out).positions = v).is_some()
        }
        BackgroundSize if a.bg.sizes.len() == b.bg.sizes.len() => {
            let v: Option<Vec<_>> = a.bg.sizes.iter().zip(&b.bg.sizes).map(|p| match p {
                (BgSize::Len(ax, ay), BgSize::Len(bx, by)) => {
                    let one = |x: &Size, y: &Size| if x == y { Some(*x) } else { mix_size(*x, *y, t) };
                    Some(BgSize::Len(one(ax, bx)?, one(ay, by)?))
                }
                (x, y) if x == y => Some(*x),
                _ => None,
            }).collect();
            v.map(|v| background(out).sizes = v).is_some()
        }
        _ => false,
    }
}

fn background(s: &mut Style) -> &mut Backgrounds {
    Rc::make_mut(&mut s.bg)
}

/// The properties whose changes can be smoothed.
const SMOOTH: &[Prop] = {
    use Prop::*;
    &[
        Width, Height, MinWidth, MaxWidth, MinHeight, MaxHeight, MarginTop, MarginRight, MarginBottom, MarginLeft, PaddingTop, PaddingRight,
        PaddingBottom, PaddingLeft, Top, Right, Bottom, Left, BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth,
        BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor, BorderTopLeftRadius, BorderTopRightRadius,
        BorderBottomRightRadius, BorderBottomLeftRadius, Color, BackgroundColor, Fill, Stroke, StrokeWidth, OutlineWidth, OutlineOffset,
        OutlineColor, Opacity, FontSize, FontWeight, LineHeight, LetterSpacing, WordSpacing, TextIndent, FlexGrow, FlexShrink, FlexBasis,
        RowGap, ColumnGap, ZIndex, Visibility, BoxShadow, Transform, Translate, Rotate, Scale, TransformOrigin, Filter, BackdropFilter,
        BackgroundPosition, BackgroundSize,
    ]
};

/// Do two styles agree on a property?
fn same(a: &Style, b: &Style, p: Prop) -> bool {
    use Prop::*;
    match p {
        // `currentcolor` changes with the text's.
        BorderTopColor | BorderRightColor | BorderBottomColor | BorderLeftColor => {
            let i = p as usize - BorderTopColor as usize;
            a.bc(i) == b.bc(i)
        }
        OutlineColor => a.outline.2 == b.outline.2,
        _ => {
            let mut c = a.clone();
            copy_prop(&mut c, b, p);
            c == *a
        }
    }
}

// ───────────────────────────── running ─────────────────────────────

#[derive(Debug)]
struct Transition {
    prop: Prop,
    from: Rc<Style>,
    to: Rc<Style>,
    start: f64,
    time: f32,
    ease: Ease,
}

#[derive(Debug)]
struct Animation {
    name: Rc<str>,
    start: f64,
    /// When it was paused, if it is.
    paused: Option<f64>,
    /// Rounds told to scripts so far; `u32::MAX` once the end was.
    told: Option<u32>,
}

#[derive(Debug)]
struct State {
    base: Rc<Style>,
    shown: Rc<Style>,
    transitions: Vec<Transition>,
    animations: Vec<Animation>,
}

/// An animation started by a script. Any change to it makes a new one with another name.
#[derive(Debug)]
pub struct Scripted {
    pub id: u32,
    pub name: Rc<str>,
    pub frames: Rc<Keyframes>,
    pub time: f32,
    pub delay: f32,
    pub count: f32,
    pub direction: u8,
    pub fill: u8,
    /// Over the whole of each round.
    pub ease: Ease,
    /// How far it was when it took this form.
    pub at: f64,
    pub paused: bool,
}

/// Something that began or ended, for scripts to hear of.
pub struct Event {
    pub node: NodeId,
    pub kind: &'static str,
    /// The animation's name, or the property's.
    pub name: String,
    pub elapsed: f32,
}

/// The time of a page's animations, and what is under way.
#[derive(Default)]
pub struct Clock {
    /// Milliseconds.
    pub now: f64,
    /// Time passes. Otherwise everything that comes to an end already has.
    pub live: bool,
    states: HashMap<(NodeId, u8), State>,
    /// Elements that will look different a moment from now.
    pub moving: crate::map::HashSet<NodeId>,
    pub events: Vec<Event>,
}

/// Where an animation is: progress within the current round (0 to 1), or `None` when it does not
/// apply, and whether it is still going to change.
fn progress(local: f64, time: f32, count: f32, direction: u8, fill: u8) -> (Option<f32>, bool, u32) {
    let total = time as f64 * count as f64;
    let total = if total.is_nan() { 0.0 } else { total };
    let turned = |round: f64, p: f32| match direction {
        1 => 1.0 - p,
        2 if round % 2.0 >= 1.0 => 1.0 - p,
        3 if round % 2.0 < 1.0 => 1.0 - p,
        _ => p,
    };
    if local < 0.0 {
        return ((fill & 2 != 0).then(|| turned(0.0, 0.0)), true, 0);
    }
    if local >= total {
        // At its end it stays on the last moment of its last round.
        let last = (count.ceil() as f64 - 1.0).max(0.0);
        let p = if count.fract() == 0.0 && count > 0.0 { 1.0 } else { count.fract() };
        return ((fill & 1 != 0).then(|| turned(last, p)), false, u32::MAX);
    }
    let round = (local / time as f64).floor();
    (Some(turned(round, (local / time as f64 - round) as f32)), true, round as u32)
}

impl Clock {
    /// Is anything under way, or could a change start something?
    pub fn knows(&self, node: NodeId, which: u8) -> bool {
        self.states.contains_key(&(node, which))
    }

    /// What was under way on an element that is no longer shown is over.
    pub fn forget(&mut self, node: NodeId) {
        if !self.states.is_empty() {
            for which in 0..3 {
                self.states.remove(&(node, which));
            }
        }
    }

    /// How an element looks now, given the style its rules come to. `frame` computes the style that
    /// a keyframe's declarations give it.
    pub fn show(&mut self, node: NodeId, which: u8, base: Rc<Style>, keyframes: &HashMap<String, Rc<Keyframes>>, scripted: &[Rc<Scripted>], frame: &dyn Fn(&Style, &[Decl]) -> Style) -> Rc<Style> {
        let key = (node, which);
        let spec = base.anim.clone();
        let old = self.states.remove(&key);
        if !spec.any() && scripted.is_empty() {
            return base;
        }
        let now = self.now;
        let (mut transitions, mut animations, before) = match old {
            Some(s) => (s.transitions, s.animations, Some((s.base, s.shown))),
            None => (Vec::new(), Vec::new(), None),
        };
        let mut moving = false;

        // Transitions: from what is shown to what the rules now say.
        let hidden = |s: &Style| s.display == crate::css::Display::None;
        match &before {
            Some((was, shown)) if self.live && !hidden(was) && !hidden(&base) => {
                if !Rc::ptr_eq(was, &base) && **was != *base {
                    for &p in SMOOTH {
                        if same(was, &base, p) {
                            continue;
                        }
                        transitions.retain(|t| t.prop != p);
                        let Some((time, ease, delay)) = spec.transition(p) else { continue };
                        let mut probe = (*base).clone();
                        if blend(&mut probe, shown, &base, p, 0.5) {
                            transitions.push(Transition { prop: p, from: shown.clone(), to: base.clone(), start: now + delay as f64, time, ease: ease.clone() });
                            self.events.push(Event { node, kind: "transitionrun", name: prop_name(p), elapsed: 0.0 });
                        }
                    }
                }
            }
            _ => transitions.clear(),
        }
        let mut out = (*base).clone();
        transitions.retain(|t| {
            let local = now - t.start;
            if local >= t.time as f64 {
                self.events.push(Event { node, kind: "transitionend", name: prop_name(t.prop), elapsed: t.time / 1000.0 });
                return false;
            }
            moving = true;
            let k = if local <= 0.0 { 0.0 } else { t.ease.at((local / t.time as f64) as f32) };
            blend(&mut out, &t.from, &t.to, t.prop, k);
            true
        });

        // Animations, kept going as long as they are named.
        let mut kept = Vec::new();
        for (i, name) in spec.names.iter().enumerate() {
            let Some(name) = name else { continue };
            let Some(frames) = keyframes.get(&**name) else { continue };
            let mut a = match animations.iter().position(|a| a.name == *name) {
                Some(k) => animations.remove(k),
                None => Animation { name: name.clone(), start: now, paused: None, told: None },
            };
            fn at<T: Clone>(l: &[T], i: usize) -> T {
                l[i % l.len()].clone()
            }
            let (time, count, delay) = (at(&spec.time, i).max(0.0), at(&spec.count, i), at(&spec.delay, i));
            match (at(&spec.paused, i), a.paused) {
                (true, None) => a.paused = Some(now),
                (false, Some(p)) => {
                    a.start += now - p;
                    a.paused = None;
                }
                _ => {}
            }
            let local = if self.live {
                a.paused.unwrap_or(now) - a.start - delay as f64
            } else if count.is_finite() {
                f64::MAX
            } else {
                0.0
            };
            let (p, more, round) = progress(local, time, count, at(&spec.direction, i), at(&spec.fill, i));
            if self.live && local >= 0.0 {
                let elapsed = |r: f32| r * time / 1000.0;
                if a.told.is_none() {
                    self.events.push(Event { node, kind: "animationstart", name: name.to_string(), elapsed: 0.0 });
                }
                if round == u32::MAX && a.told != Some(u32::MAX) {
                    self.events.push(Event { node, kind: "animationend", name: name.to_string(), elapsed: elapsed(count) });
                } else if round != u32::MAX && a.told.is_some_and(|t| t < round) {
                    self.events.push(Event { node, kind: "animationiteration", name: name.to_string(), elapsed: elapsed(round as f32) });
                }
                a.told = Some(round);
            }
            moving |= more && a.paused.is_none();
            if let Some(p) = p {
                pose(&mut out, frames, p, &at(&spec.ease, i), frame);
            }
            kept.push(a);
        }
        for s in scripted {
            let start = match animations.iter().position(|a| a.name == s.name) {
                Some(k) => animations.remove(k).start,
                None => now - s.at,
            };
            let at = if s.paused {
                s.at
            } else if self.live {
                now - start
            } else if s.count.is_finite() {
                f64::MAX
            } else {
                0.0
            };
            let (p, more, _) = progress(at - s.delay as f64, s.time, s.count, s.direction, s.fill);
            moving |= more && !s.paused;
            if let Some(p) = p {
                pose(&mut out, &s.frames, s.ease.at(p), &Ease::Linear, frame);
            }
            kept.push(Animation { name: s.name.clone(), start, paused: None, told: None });
        }
        let shown = if out == *base { base.clone() } else { Rc::new(out) };
        if moving && self.live {
            self.moving.insert(node);
        }
        self.states.insert(key, State { base, shown: shown.clone(), transitions, animations: kept });
        shown
    }

    /// Forget elements that are gone.
    pub fn keep(&mut self, alive: impl Fn(NodeId) -> bool) {
        self.states.retain(|k, _| alive(k.0));
        self.moving.retain(|n| alive(*n));
    }
}

/// Give `out` the look of an animation at progress `p`.
fn pose(out: &mut Style, frames: &Keyframes, p: f32, ease: &Ease, frame: &dyn Fn(&Style, &[Decl]) -> Style) {
    let under = out.clone();
    let mut props: Vec<Prop> = Vec::new();
    let mut styles: Vec<Style> = Vec::new();
    let mut sets: Vec<Vec<Prop>> = Vec::new();
    for (_, decls, _) in &frames.frames {
        let st = frame(&under, decls);
        let mut mine: Vec<Prop> = decls.iter().map(|d| d.0).filter(|p| !matches!(p, Prop::Custom | Prop::Deferred)).collect();
        // Declarations with `var()` only say what they set once worked out.
        if decls.iter().any(|d| d.0 == Prop::Deferred) {
            mine.extend(SMOOTH.iter().filter(|p| !same(&under, &st, **p)));
        }
        for q in &mine {
            if !props.contains(q) {
                props.push(*q);
            }
        }
        styles.push(st);
        sets.push(mine);
    }
    for q in props {
        // The frames before and after that say something about this property; the element's own
        // style stands in at either end.
        let has: Vec<usize> = (0..sets.len()).filter(|&i| sets[i].contains(&q)).collect();
        let before = has.iter().rev().copied().find(|&i| frames.frames[i].0 <= p);
        let after = has.iter().copied().find(|&i| frames.frames[i].0 > p);
        let (t0, a, e) = before.map_or((0.0, &under, ease), |i| (frames.frames[i].0, &styles[i], frames.frames[i].2.as_ref().unwrap_or(ease)));
        let (t1, b) = after.map_or((1.0, before.filter(|&i| frames.frames[i].0 >= 1.0).map_or(&under, |i| &styles[i])), |i| (frames.frames[i].0, &styles[i]));
        let t = if t1 > t0 { e.at((p - t0) / (t1 - t0)) } else { 1.0 };
        if !blend(out, a, b, q, t) {
            copy_prop(out, if t < 0.5 { a } else { b }, q);
        }
    }
}

/// The name of a property, as events give it.
fn prop_name(p: Prop) -> String {
    let mut out = String::new();
    for c in format!("{p:?}").chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// Can `b` take the place of `a` without laying the page out again?
pub fn only_paint(a: &Style, b: &Style) -> bool {
    if a.contains_abs() != b.contains_abs() || (a.fx != b.fx && !(a.anim.any() && b.anim.any())) || (a.visibility == Visibility::Collapse) != (b.visibility == Visibility::Collapse) {
        return false;
    }
    if (0..4).any(|i| a.bw(i) != b.bw(i)) || b.border_style.contains(&BorderStyle::None) != a.border_style.contains(&BorderStyle::None) {
        return false;
    }
    let mut c = a.clone();
    (c.fx, c.bg, c.box_shadow, c.vars, c.local_vars, c.anim) = (b.fx.clone(), b.bg.clone(), b.box_shadow.clone(), b.vars.clone(), b.local_vars.clone(), b.anim.clone());
    (c.color, c.background_color, c.border_color, c.border_style, c.opacity) = (b.color, b.background_color, b.border_color, b.border_style, b.opacity);
    (c.outline, c.radius, c.visibility, c.pointer_events, c.cursor, c.z_index) = (b.outline, b.radius, b.visibility, b.pointer_events, b.cursor, b.z_index);
    c.text_decoration = b.text_decoration;
    c == *b
}
