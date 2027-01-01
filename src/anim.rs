//! Transitions and `@keyframes` animations: how they are written, and what an element looks like
//! at a moment in time.

use crate::css::{ident, longhands, parse_declarations, BorderStyle, Color, Decl, Prop, Tok, Visibility};
use crate::dom::NodeId;
use crate::effects::{mul, tint, Backgrounds, BgSize, Effects, Filter, Matrix, Step, IDENTITY};
use crate::gridcss::{Bound, Part as Piece, Template, Track};
use crate::look::{Look, Part};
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
        // Those are names nothing may have.
        "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "default" => return None,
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
    // No time at all may pass, but not less than that; `none` is the only thing in its list.
    let span = |t: &Tok| time(t).filter(|t| *t >= 0.0);
    let alone = |l: &[Which]| l.len() < 2 || !l.contains(&Which::None);
    let timed = |times: &[f32]| times.len() <= 2 && times.first().is_none_or(|t| *t >= 0.0);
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
                if !timed(&times) {
                    return None;
                }
                s.which.push(w.unwrap_or(Which::All));
                s.t_time.push(times.first().copied().unwrap_or(0.0));
                s.t_delay.push(times.get(1).copied().unwrap_or(0.0));
                s.t_ease.push(e.unwrap_or(EASE));
            }
            return alone(&s.which).then(|| (TRANSITION.to_vec(), s));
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
                if !timed(&times) {
                    return None;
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
            s.which = each(&parts, which).filter(|l| alone(l))?;
            Prop::TransitionProperty
        }
        "transition-duration" => {
            s.t_time = each(&parts, span)?;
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
            s.time = each(&parts, |t| if ident(t).as_deref() == Some("auto") { Some(0.0) } else { span(t) })?;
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

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn mix_size(a: Size, b: Size, t: f32) -> Option<Size> {
    let parts = |s: Size| match s {
        Size::Px(v) => Some((v, 0.0)),
        Size::Pct(p) => Some((0.0, p)),
        Size::Calc(v, p) => Some((v, p)),
        _ => None,
    };
    let ((ax, ap), (bx, bp)) = (parts(a)?, parts(b)?);
    Some(match (mix(ax, bx, t), mix(ap, bp, t)) {
        (x, 0.0) => Size::Px(x),
        (x, p) if ax == 0.0 && bx == 0.0 && x == 0.0 => Size::Pct(p),
        (x, p) => Size::Calc(x, p),
    })
}

/// Grid 1, 7.2.5: track lists of the same make go from one to the other track by track. Names of
/// lines, and a track that is not of the same kind, change half way.
fn mix_tracks(a: &Rc<Template<Size>>, b: &Rc<Template<Size>>, t: f32) -> Option<Rc<Template<Size>>> {
    let one = |x: Bound<Size>, y: Bound<Size>| {
        let size = |x, y| mix_size(x, y, t).map(|s| match s {
            Size::Px(v) => Size::Px(v.max(0.0)),
            Size::Pct(p) => Size::Pct(p.max(0.0)),
            s => s,
        });
        match (x, y) {
            (Bound::Len(x), Bound::Len(y)) => size(x, y).map(Bound::Len),
            (Bound::Fit(x), Bound::Fit(y)) => size(x, y).map(Bound::Fit),
            (Bound::Fr(x), Bound::Fr(y)) => Some(Bound::Fr(mix(x, y, t).max(0.0))),
            _ => (x == y).then_some(x),
        }
    };
    let late = t >= 0.5;
    // What of a track cannot be blended changes half way.
    let either = |x, y| one(x, y).unwrap_or(if late { y } else { x });
    // Repetitions have to be alike, so many of so many tracks; how many an automatic one has is not known.
    fn alike(a: &[Piece], b: &[Piece]) -> bool {
        let tracks = |l: &[Piece]| l.iter().filter(|p| !matches!(p, Piece::Names(_))).cloned().collect::<Vec<_>>();
        let (a, b) = (tracks(a), tracks(b));
        a.len() == b.len() && a.iter().zip(&b).all(|p| match p {
            (Piece::Track(_), Piece::Track(_)) => true,
            (Piece::Repeat(n, x), Piece::Repeat(m, y)) => n == m && alike(x, y),
            _ => false,
        })
    }
    if a.subgrid || b.subgrid || a.repeat.is_some() || b.repeat.is_some() || a.tracks.is_empty() || !alike(&a.parts, &b.parts) {
        return None;
    }
    let mut out = (**if late { b } else { a }).clone();
    // The two ends of `minmax()` each go their own way, but only to those of another `minmax()`.
    let ranged = |t: &Track<Size>| t.min != t.max && !(matches!(t.min, Bound::Auto) && matches!(t.max, Bound::Fr(_) | Bound::Fit(_)));
    let track = |x: &Track<Size>, y: &Track<Size>| match (one(x.min, y.min), one(x.max, y.max)) {
        (Some(min), Some(max)) => Track { min, max },
        _ if ranged(x) && ranged(y) => Track { min: either(x.min, y.min), max: either(x.max, y.max) },
        _ => if late { *y } else { *x },
    };
    out.tracks = a.tracks.iter().zip(&b.tracks).map(|(x, y)| track(x, y)).collect();
    Some(Rc::new(out))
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
    let still = |f: &Filter<f32>| match f {
        Filter::Blur(_) => Filter::Blur(0.0),
        Filter::Colors(n @ ("brightness" | "contrast" | "saturate"), ..) => tint(n, 1.0),
        Filter::Colors(n, ..) => tint(n, 0.0),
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
            (Filter::Colors(n, p, _), Filter::Colors(m, q, _)) if n == m => match (n, mix(p, q, t)) {
                ("hue-rotate", k) => tint(n, k),
                ("invert" | "grayscale" | "sepia", k) => tint(n, k.clamp(0.0, 1.0)),
                (_, k) => tint(n, k.max(0.0)),
            },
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
            if let Size::Pct(v) = out.$($f)+ {
                out.$($f)+ = Size::Pct(v.max(0.0));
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
        BorderTopLeftRadius | BorderTopRightRadius | BorderBottomRightRadius | BorderBottomLeftRadius => {
            let i = p as usize - BorderTopLeftRadius as usize;
            let ((ax, ay), (bx, by)) = (a.corner(i), b.corner(i));
            let least = |s: Size| match s {
                Size::Px(v) => Size::Px(v.max(0.0)),
                Size::Pct(v) => Size::Pct(v.max(0.0)),
                s => s,
            };
            match (mix_size(ax, bx, t), mix_size(ay, by, t)) {
                (Some(x), Some(y)) => {
                    out.round(i, (least(x), least(y)));
                    true
                }
                _ => false,
            }
        }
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
        // Slanted by so much: what is upright leans by nothing.
        FontStyle => {
            let lean = |s: &Style| (s.look.lean.is_some() || !s.italic).then(|| s.look.slope(s.italic));
            let (Some(x), Some(y)) = (lean(a), lean(b)) else { return false };
            let by = (mix(x, y, t).clamp(-90.0, 90.0) * 100.0).round() as i32;
            Look::set(&mut out.look, &mut out.italic, &if by == 0 { Part::Lean(false, None) } else { Part::Lean(by >= 1400, Some(by)) });
            true
        }
        FontStretch => {
            let wide = mix(a.look.wider as f32, b.look.wider as f32, t).round().max(-10000.0) as i32;
            Look::set(&mut out.look, &mut out.italic, &Part::Wider(wide));
            true
        }
        // Only the same axes go together.
        FontVariationSettings => {
            let (x, y) = (&a.look.places, &b.look.places);
            if x.is_empty() || x.len() != y.len() || x.iter().zip(y.iter()).any(|(x, y)| x.0 != y.0) {
                return false;
            }
            let at = x.iter().zip(y.iter()).map(|(x, y)| (x.0, mix(f32::from_bits(x.1), f32::from_bits(y.1), t).to_bits())).collect();
            Look::set(&mut out.look, &mut out.italic, &Part::Places(at));
            true
        }
        FontSizeAdjust => match (a.look.adjust, b.look.adjust) {
            (Some((m, Some(x))), Some((n, Some(y)))) if m == n => {
                let to = mix(f32::from_bits(x), f32::from_bits(y), t).max(0.0);
                Look::set(&mut out.look, &mut out.italic, &Part::Adjust(Some((m, Some(to.to_bits())))));
                true
            }
            _ => false,
        },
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
        FlexGrow => {
            out.flex_grow = mix(a.flex_grow, b.flex_grow, t).max(0.0);
            true
        }
        FlexShrink => {
            out.flex_shrink = mix(a.flex_shrink, b.flex_shrink, t).max(0.0);
            true
        }
        Order => {
            out.order = (mix(a.order as f32, b.order as f32, t) + 0.5).floor() as i32;
            true
        }
        FlexBasis => length!(flex_basis),
        GridTemplateColumns => mix_tracks(&a.grid_columns, &b.grid_columns, t).map(|v| out.grid_columns = v).is_some(),
        GridTemplateRows => mix_tracks(&a.grid_rows, &b.grid_rows, t).map(|v| out.grid_rows = v).is_some(),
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
        TextShadow => {
            let list = |s: &Style| s.text_shadow.iter().map(|(sh, own)| if *own { ShadowC { color: s.color, ..*sh } } else { *sh }).collect::<Vec<_>>();
            mix_shadows(&list(a), &list(b), t).map(|s| out.text_shadow = s.iter().map(|s| (*s, false)).collect()).is_some()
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
        _ if crate::rare::known(p) => crate::rare::between(out, a, b, p, t),
        _ => crate::svgcss::between(a, b, t, p, out),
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
        OutlineColor, Opacity, FontSize, FontWeight, FontStyle, FontStretch, FontVariationSettings, FontSizeAdjust, LineHeight, LetterSpacing, WordSpacing, TextShadow, TextIndent, FlexGrow, FlexShrink, FlexBasis, Order, GridTemplateColumns, GridTemplateRows,
        RowGap, ColumnGap, ZIndex, Visibility, BoxShadow, Transform, Translate, Rotate, Scale, TransformOrigin, Filter, BackdropFilter,
        BackgroundPosition, BackgroundSize, FillOpacity, StrokeOpacity, StrokeMiterlimit, StrokeDasharray, StrokeDashoffset, StopColor, StopOpacity, FloodColor, FloodOpacity,
        Cx, Cy, R, Rx, Ry, X, Y, D, ObjectPosition, DecorationColor, DecorationThickness, UnderlineOffset, CaretColor, AccentColor, TextFillColor, TextStrokeWidth, TextStrokeColor,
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
    c.radius_down = b.radius_down.clone();
    (c.text_decoration, c.decos) = (b.text_decoration, b.decos.clone());
    if crate::rare::only_paint(a, b) {
        (c.rare, c.rare_down) = (b.rare.clone(), b.rare_down.clone());
    }
    c.text_shadow = b.text_shadow.clone();
    (c.user_select, c.selection) = (b.user_select, b.selection.clone());
    c == *b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::tokenize;
    use crate::page::Page;

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.01, "{a} is not {b}");
    }

    /// Of lengths in animations of many minutes: the clock is the machine's, and a busy one may
    /// take some of a second to get from one step of a test to the next.
    fn about(a: f32, b: f32) {
        assert!((a - b).abs() < 0.9, "{a} is not about {b}");
    }

    fn ease(text: &str) -> Option<Ease> {
        let toks: Vec<Tok> = tokenize(text).into_iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        assert_eq!(toks.len(), 1, "{text}");
        Ease::parse(&toks[0])
    }

    #[test]
    fn easings_bend_time_as_they_are_drawn() {
        // The curves with names, at their ends and in the middle.
        for name in ["linear", "ease", "ease-in", "ease-out", "ease-in-out"] {
            let e = ease(name).unwrap();
            (near(e.at(0.0), 0.0), near(e.at(1.0), 1.0));
        }
        near(ease("linear").unwrap().at(0.3), 0.3);
        near(ease("ease").unwrap().at(0.5), 0.8024);
        near(ease("ease-in").unwrap().at(0.5), 0.3154);
        near(ease("ease-out").unwrap().at(0.5), 0.6846);
        near(ease("ease-in-out").unwrap().at(0.5), 0.5);
        assert_eq!(ease("EASE"), Some(EASE));
        assert_eq!(ease("cubic-bezier(0.25, 0.1, 0.25, 1)"), Some(EASE));
        // A curve may go beyond its ends on the way, but only upwards and downwards.
        let over = ease("cubic-bezier(0.5, 2, 0.5, -1)").unwrap();
        assert!(over.at(0.2) > 0.5 && over.at(0.8) < 0.5);
        near(over.at(0.5), 0.5);
        for bad in ["cubic-bezier(0, 0, 1)", "cubic-bezier(0, 0, 1, x)", "bounce", "wobble(1)", "1s", "linear(1)", "linear(a, b)"] {
            assert_eq!(ease(bad), None, "{bad}");
        }

        // Steps: the jump at the end of each unless said otherwise.
        let at = |text: &str, t: f32| ease(text).unwrap().at(t);
        for (t, want) in [(0.0, 0.0), (0.24, 0.0), (0.25, 0.25), (0.6, 0.5), (0.99, 0.75), (1.0, 1.0)] {
            near(at("steps(4)", t), want);
            near(at("steps(4, end)", t), want);
            near(at("steps(4, jump-end)", t), want);
        }
        for (t, want) in [(0.0, 0.25), (0.24, 0.25), (0.25, 0.5), (0.99, 1.0), (1.0, 1.0)] {
            near(at("steps(4, start)", t), want);
            near(at("steps(4, jump-start)", t), want);
        }
        for (t, want) in [(0.0, 0.0), (0.3, 0.25), (0.5, 0.5), (0.9, 1.0), (1.0, 1.0)] {
            near(at("steps(5, jump-none)", t), want);
        }
        for (t, want) in [(0.0, 0.25), (0.4, 0.5), (0.7, 0.75), (1.0, 1.0)] {
            near(at("steps(3, jump-both)", t), want);
        }
        (near(at("step-start", 0.0), 1.0), near(at("step-start", 0.5), 1.0));
        (near(at("step-end", 0.0), 0.0), near(at("step-end", 0.99), 0.0), near(at("step-end", 1.0), 1.0));

        // linear(): straight lines between points; those without a place are spread evenly.
        let l = ease("linear(0, 0.25 75%, 1)").unwrap();
        assert_eq!(l, Ease::Points(vec![(0.0, 0.0), (0.75, 0.25), (1.0, 1.0)]));
        (near(l.at(0.375), 0.125), near(l.at(0.875), 0.625), near(l.at(0.0), 0.0), near(l.at(1.0), 1.0));
        assert_eq!(ease("linear(0, 1, 0, 1, 0)"), Some(Ease::Points(vec![(0.0, 0.0), (0.25, 1.0), (0.5, 0.0), (0.75, 1.0), (1.0, 0.0)])));
        near(ease("linear(0, 2, 1)").unwrap().at(0.25), 1.0);
        // One output held over a stretch, and a sudden jump where two points share a place.
        assert_eq!(ease("linear(0, 0.5 25% 75%, 1)"), Some(Ease::Points(vec![(0.0, 0.0), (0.25, 0.5), (0.75, 0.5), (1.0, 1.0)])));
        let jump = ease("linear(0, 0 50%, 1 50%, 1)").unwrap();
        (near(jump.at(0.49), 0.0), near(jump.at(0.5), 1.0), near(jump.at(0.8), 1.0));
    }

    #[test]
    fn curves_and_steps_that_cannot_be_are_not_taken() {
        // CSS Easing Functions 1: the x of both control points must lie from 0 to 1, a step
        // function has at least one step, and with `jump-none` at least two.
        for bad in ["cubic-bezier(1.5, 0, 0, 1)", "cubic-bezier(0, 0, -0.1, 1)", "steps(0)", "steps(-2, start)", "steps(1, jump-none)", "steps(1.5)", "steps(2, sideways)"] {
            assert_eq!(ease(bad), None, "{bad}");
        }
        assert_eq!(ease("steps(2, jump-none)"), Some(Ease::Steps(2.0, false, false)));
        assert_eq!(ease("steps(1)"), Some(Ease::Steps(1.0, false, true)));
    }

    fn spec(name: &str, value: &str) -> Option<(Vec<Prop>, Spec)> {
        parse(name, &tokenize(value))
    }

    #[test]
    fn transitions_are_read_as_written() {
        let (props, s) = spec("transition", "opacity 2s ease-in 500ms, transform 100ms, 1s").unwrap();
        assert_eq!(props, TRANSITION);
        assert_eq!(s.which, [Which::Props("opacity".into(), vec![Prop::Opacity]), Which::Props("transform".into(), vec![Prop::Transform]), Which::All]);
        assert_eq!((&s.t_time, &s.t_delay), (&vec![2000.0, 100.0, 1000.0], &vec![500.0, 0.0, 0.0]));
        assert_eq!(s.t_ease, [Ease::Cubic(0.42, 0.0, 1.0, 1.0), EASE, EASE]);
        assert!(s.moves() && s.any());
        // The first time is how long, the second how long to wait, wherever they stand.
        let (_, s) = spec("transition", "linear 1s margin-left -2s").unwrap();
        assert_eq!((s.t_time, s.t_delay, s.t_ease), (vec![1000.0], vec![-2000.0], vec![Ease::Linear]));
        assert_eq!(s.which, [Which::Props("margin-left".into(), vec![Prop::MarginLeft])]);
        // Shorthands stand for their longhands; what is not known has nothing to change.
        let (_, s) = spec("transition", "margin 1s, inset 1s, background 1s, wibble 1s, none 1s, -webkit-transform 1s").unwrap();
        let named = |w: &Which| match w {
            Which::Props(n, l) => (n.to_string(), l.len()),
            other => (format!("{other:?}"), 0),
        };
        assert_eq!(s.which.iter().map(named).collect::<Vec<_>>(), [("margin".to_string(), 4), ("inset".to_string(), 4), ("background".to_string(), 3), ("wibble".to_string(), 0), ("None".to_string(), 0), ("transform".to_string(), 1)]);
        assert_eq!(s.transition(Prop::MarginTop).map(|t| t.0), Some(1000.0));
        assert_eq!(s.transition(Prop::Opacity), None);
        for bad in ["opacity transform 1s", "1s,, 2s", "", "opacity 1s 2s 3s 4s junk more"] {
            assert_eq!(spec("transition", bad).map(|s| s.1.which), None, "{bad}");
        }
        // The longhands, each a list.
        let (props, s) = spec("transition-property", "opacity, all, none").unwrap();
        assert_eq!((props, s.which.len(), &s.which[1], &s.which[2]), (vec![Prop::TransitionProperty], 3, &Which::All, &Which::None));
        assert_eq!(spec("transition-duration", "1s, 250ms").unwrap().1.t_time, [1000.0, 250.0]);
        assert_eq!(spec("transition-delay", "-1S, 0s").unwrap().1.t_delay, [-1000.0, 0.0]);
        assert_eq!(spec("transition-timing-function", "linear, steps(2)").unwrap().1.t_ease, [Ease::Linear, Ease::Steps(2.0, false, true)]);
        for (name, bad) in [("transition-duration", "1px"), ("transition-duration", "fast"), ("transition-delay", "1s 2s"), ("transition-timing-function", "slow"), ("transition-property", "1s"), ("transition-wibble", "1s")] {
            assert!(spec(name, bad).is_none(), "{name}: {bad}");
        }
        // Nothing takes time unless a time is given; a wait alone is time too.
        assert!(!Spec::none().moves() && !Spec::none().any());
        assert_eq!(Spec::none().transition(Prop::Opacity), None);
        let (_, waits) = spec("transition", "opacity 0s 1s").unwrap();
        assert!(waits.moves());
        assert_eq!(waits.transition(Prop::Opacity).map(|t| (t.0, t.2)), Some((0.0, 1000.0)));
        // Of two that name a property the later is the one meant, and lists of other lengths go round.
        let mut both = spec("transition-property", "opacity, width, opacity").unwrap().1;
        both.copy(&spec("transition-duration", "1s, 2s").unwrap().1, Prop::TransitionDuration);
        both.copy(&spec("transition-delay", "5s").unwrap().1, Prop::TransitionDelay);
        both.copy(&spec("transition-timing-function", "linear, ease").unwrap().1, Prop::TransitionTiming);
        assert_eq!(both.transition(Prop::Opacity), Some((1000.0, &Ease::Linear, 5000.0)));
        assert_eq!(both.transition(Prop::Width), Some((2000.0, &EASE, 5000.0)));
    }

    #[test]
    fn animations_are_read_as_written() {
        let (props, s) = spec("animation", "spin 2s linear 1s infinite alternate both paused, 'my anim' 300ms 3 reverse forwards, none").unwrap();
        assert_eq!(props, ANIMATION);
        assert_eq!(s.names, [Some("spin".into()), Some("my anim".into()), None]);
        assert_eq!((&s.time, &s.delay), (&vec![2000.0, 300.0, 0.0], &vec![1000.0, 0.0, 0.0]));
        assert_eq!(s.ease, [Ease::Linear, EASE, EASE]);
        assert_eq!(s.count, [f32::INFINITY, 3.0, 1.0]);
        assert_eq!((&s.direction, &s.fill, &s.paused), (&vec![2, 1, 0], &vec![3, 1, 0], &vec![true, false, false]));
        assert!(s.any() && !s.moves());
        // A word that could be a setting is one the first time, and the name the next.
        let (_, s) = spec("animation", "ease-in ease-out 1s").unwrap();
        assert_eq!((s.ease, s.names), (vec![Ease::Cubic(0.42, 0.0, 1.0, 1.0)], vec![Some("ease-out".into())]));
        let (_, s) = spec("animation", "running paused backwards alternate-reverse 2.5").unwrap();
        assert_eq!((s.paused, s.names, s.fill, s.direction, s.count), (vec![false], vec![Some("paused".into())], vec![2], vec![3], vec![2.5]));
        for bad in ["a b 1s", "1s,", "spin 1s 5px"] {
            assert!(spec("animation", bad).is_none(), "{bad}");
        }
        // The longhands.
        assert_eq!(spec("animation-name", "a, none, 'b c'").unwrap().1.names, [Some("a".into()), None, Some("b c".into())]);
        assert_eq!(spec("animation-duration", "2s, auto, 5ms").unwrap().1.time, [2000.0, 0.0, 5.0]);
        assert_eq!(spec("animation-delay", "-500ms").unwrap().1.delay, [-500.0]);
        assert_eq!(spec("animation-timing-function", "step-start, linear").unwrap().1.ease, [Ease::Steps(1.0, true, false), Ease::Linear]);
        assert_eq!(spec("animation-iteration-count", "infinite, 0, 1.5").unwrap().1.count, [f32::INFINITY, 0.0, 1.5]);
        assert_eq!(spec("animation-direction", "normal, reverse, alternate, alternate-reverse").unwrap().1.direction, [0, 1, 2, 3]);
        assert_eq!(spec("animation-fill-mode", "none, forwards, backwards, both").unwrap().1.fill, [0, 1, 2, 3]);
        assert_eq!(spec("animation-play-state", "paused, running").unwrap().1.paused, [true, false]);
        for (name, bad) in [
            ("animation-name", "1"),
            ("animation-duration", "long"),
            ("animation-delay", "auto"),
            ("animation-timing-function", "5"),
            ("animation-iteration-count", "-1"),
            ("animation-iteration-count", "forever"),
            ("animation-direction", "sideways"),
            ("animation-direction", "1"),
            ("animation-fill-mode", "all"),
            ("animation-play-state", "stopped"),
            ("animation-play-state", "1"),
        ] {
            assert!(spec(name, bad).is_none(), "{name}: {bad}");
        }
        // Each longhand is taken over by itself.
        let from = spec("animation", "go 3s steps(2) 1s 4 reverse both paused").unwrap().1;
        let mut to = Spec::none();
        for p in ANIMATION {
            to.copy(&from, p);
        }
        to.copy(&from, Prop::Opacity);
        assert_eq!(to, from);
    }

    #[test]
    fn keyframes_are_read_in_the_order_of_their_times() {
        let k = parse_keyframes(&tokenize(
            "to { opacity: 1 } 50%, 25% { opacity: 0.5; animation-timing-function: linear; animation-name: other; transition: none } \
             from { opacity: 0; width: 10px !important } 150% { opacity: 9 } -10% { opacity: 9 } sideways { opacity: 9 } FROM { height: 1px }",
        ));
        assert_eq!(k.frames.iter().map(|f| f.0).collect::<Vec<_>>(), [0.0, 0.0, 0.25, 0.5, 1.0]);
        // What is marked important is not part of a frame, nor is anything of animations and transitions but the easing from there on.
        assert_eq!(k.frames.iter().map(|f| f.1[0].0).collect::<Vec<_>>(), [Prop::Opacity, Prop::Height, Prop::Opacity, Prop::Opacity, Prop::Opacity]);
        assert!(k.frames.iter().all(|f| f.1.iter().all(|d| !matches!(d.0, Prop::Width | Prop::AnimationName | Prop::AnimationTiming | Prop::TransitionProperty))));
        assert_eq!(k.frames.iter().map(|f| f.2.clone()).collect::<Vec<_>>(), [None, None, Some(Ease::Linear), Some(Ease::Linear), None]);
        assert!(parse_keyframes(&tokenize("")).frames.is_empty());
    }

    #[test]
    fn values_meet_half_way() {
        // Colours are mixed as light is: what is see-through weighs nothing.
        let (red, blue_gone) = (Color { r: 255, g: 0, b: 0, a: 255 }, Color { r: 0, g: 0, b: 255, a: 0 });
        assert_eq!(mix_color(red, blue_gone, 0.5), Color { r: 255, g: 0, b: 0, a: 128 });
        assert_eq!(mix_color(Color::rgb(0, 0, 0), Color::rgb(255, 255, 255), 0.5), Color::rgb(128, 128, 128));
        assert_eq!(mix_color(Color::rgb(10, 20, 30), Color::rgb(110, 220, 130), 0.25), Color::rgb(35, 70, 55));
        assert_eq!(mix_color(Color::TRANSPARENT, blue_gone, 0.5).a, 0);
        assert_eq!(mix_color(red, Color::rgb(0, 0, 255), 0.0), red);
        assert_eq!(mix_color(red, Color::rgb(0, 0, 255), 1.0), Color::rgb(0, 0, 255));
        // Lengths with lengths, percentages with percentages, and the two together as a sum.
        assert_eq!(mix_size(Size::Px(10.0), Size::Px(30.0), 0.5), Some(Size::Px(20.0)));
        assert_eq!(mix_size(Size::Pct(10.0), Size::Pct(50.0), 0.25), Some(Size::Pct(20.0)));
        assert_eq!(mix_size(Size::Px(100.0), Size::Pct(50.0), 0.5), Some(Size::Calc(50.0, 25.0)));
        assert_eq!(mix_size(Size::Calc(10.0, 10.0), Size::Px(30.0), 0.5), Some(Size::Calc(20.0, 5.0)));
        assert_eq!(mix_size(Size::Auto, Size::Px(30.0), 0.5), None);
        assert_eq!(mix_size(Size::Px(30.0), Size::Auto, 0.5), None);
        // Past either end, as a curve that overshoots asks for.
        assert_eq!(mix_size(Size::Px(10.0), Size::Px(30.0), 1.5), Some(Size::Px(40.0)));
    }

    #[test]
    fn an_animation_knows_where_it_is() {
        // (time since it began, length of a round, rounds, direction, fill) gives how far through the round, whether there is more to come, and the round.
        let at = |local: f64, count: f32, direction: u8, fill: u8| progress(local, 1000.0, count, direction, fill);
        // Under way.
        assert_eq!(at(250.0, 1.0, 0, 0), (Some(0.25), true, 0));
        assert_eq!(at(250.0, 1.0, 1, 0), (Some(0.75), true, 0));
        assert_eq!(at(1250.0, 3.0, 0, 0), (Some(0.25), true, 1));
        // Alternate: forwards on the first round, back on the second; alternate-reverse the other way.
        assert_eq!((at(250.0, 3.0, 2, 0).0, at(1250.0, 3.0, 2, 0).0, at(2250.0, 3.0, 2, 0).0), (Some(0.25), Some(0.75), Some(0.25)));
        assert_eq!((at(250.0, 3.0, 3, 0).0, at(1250.0, 3.0, 3, 0).0), (Some(0.75), Some(0.25)));
        // Before it begins it shows only if it fills backwards, and then as its first moment.
        assert_eq!(at(-1.0, 1.0, 0, 0), (None, true, 0));
        assert_eq!(at(-1.0, 1.0, 0, 1), (None, true, 0));
        assert_eq!((at(-1.0, 1.0, 0, 2).0, at(-1.0, 1.0, 0, 3).0), (Some(0.0), Some(0.0)));
        assert_eq!((at(-1.0, 1.0, 1, 2).0, at(-1.0, 2.0, 3, 3).0, at(-1.0, 2.0, 2, 3).0), (Some(1.0), Some(1.0), Some(0.0)));
        // After it ends it shows only if it fills forwards, and then as its last moment.
        assert_eq!(at(1000.0, 1.0, 0, 0), (None, false, u32::MAX));
        assert_eq!(at(1000.0, 1.0, 0, 2), (None, false, u32::MAX));
        assert_eq!((at(1000.0, 1.0, 0, 1).0, at(5000.0, 1.0, 0, 3).0), (Some(1.0), Some(1.0)));
        assert_eq!(at(1000.0, 1.0, 1, 1).0, Some(0.0));
        assert_eq!((at(2000.0, 2.0, 2, 1).0, at(3000.0, 3.0, 2, 1).0, at(2000.0, 2.0, 3, 1).0), (Some(0.0), Some(1.0), Some(1.0)));
        // Part of a round is where it stops.
        assert_eq!((at(2500.0, 2.5, 0, 1).0, at(1500.0, 1.5, 2, 1).0), (Some(0.5), Some(0.5)));
        // No rounds at all: over at once, at its beginning.
        assert_eq!(at(0.0, 0.0, 0, 1), (Some(0.0), false, u32::MAX));
        // For ever.
        assert_eq!(at(1.0e9 + 500.0, f32::INFINITY, 0, 0), (Some(0.5), true, 1_000_000));
        assert_eq!(progress(0.0, 0.0, f32::INFINITY, 0, 1).1, false, "no time for ever is no time");
    }

    /// A page whose clock the test moves.
    struct Show {
        net: crate::net::Net,
        fonts: crate::font::Fonts,
        page: Page,
    }

    impl Show {
        fn of(html: &str) -> Show {
            let (mut net, mut fonts) = (crate::net::Net::default(), crate::font::Fonts::new());
            let url = url::Url::parse("http://site.example/").unwrap();
            let mut page = Page::build(&url, html, &mut net, &mut fonts, 800.0, 600.0, true);
            page.hold_still();
            let mut show = Show { net, fonts, page };
            show.after(0);
            show
        }

        /// Let so many seconds pass.
        fn after(&mut self, secs: u64) {
            self.page.ahead += std::time::Duration::from_secs(secs);
            self.page.animate(&mut self.net, &mut self.fonts);
            self.page.layout(&mut self.net, &mut self.fonts, 800.0, 600.0);
        }

        fn run(&mut self, js: &str) {
            self.page.js_eval(js, &mut self.net, &mut self.fonts);
            self.page.layout(&mut self.net, &mut self.fonts, 800.0, 600.0);
        }

        fn style(&self, id: &str) -> Rc<Style> {
            let dom = &self.page.dom;
            let n = dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap();
            self.page.styles.as_ref().unwrap().styles[n].clone().unwrap()
        }
    }

    fn px(s: Size) -> f32 {
        match s {
            Size::Px(v) => v,
            other => panic!("{other:?} is not a length"),
        }
    }

    #[test]
    fn every_property_that_can_change_smoothly_does() {
        let mut p = Show::of(
            "<!DOCTYPE html><style>#a { transition: all 1000s linear; position: relative; border-style: solid; outline-style: solid }
            .x { width: 100px; height: 40px; min-width: 10px; max-width: 1000px; min-height: 0px; max-height: 500px; margin: 0 0 0 -10px; padding: 0 0 0 0;
              top: 0px; right: 0px; bottom: 10px; left: 10px; border-width: 2px 0 0 10px; border-color: rgb(0,0,0); border-radius: 0px; color: rgb(0,0,0); background-color: rgb(255,0,0);
              fill: rgb(0,0,0); stroke: rgb(0,0,0); stroke-width: 1px; outline-width: 2px; outline-offset: 0px; outline-color: rgb(0,0,0); opacity: 0.2; font-size: 10px; font-weight: 400;
              line-height: 20px; letter-spacing: 0px; text-shadow: 0px 0px 0px rgb(0,0,0); word-spacing: 0px; text-indent: 0px; flex-grow: 0; flex-shrink: 1; flex-basis: 0px; row-gap: 0px; column-gap: 0px; z-index: 1;
              visibility: hidden; box-shadow: 0 0 0 0 rgb(0,0,0); transform: translate(10px, 0px); translate: 0px 0px; rotate: 0deg; scale: 1; transform-origin: 0px 0px;
              filter: blur(2px); backdrop-filter: opacity(1); background-position: 0px 0px; background-size: 10px 10px }
            .y { width: 200px; height: 80px; min-width: 30px; max-width: 50%; min-height: 10px; max-height: 700px; margin: 8px 6px 4px 30px; padding: 20px 2px 4px 6px;
              top: 40px; right: 20px; bottom: 30px; left: 50%; border-width: 6px 4px 2px 20px; border-color: rgb(100,200,50); border-radius: 10px 20px 30px 40px; color: rgb(200,100,50); background-color: rgba(255,0,0,0.2);
              fill: rgb(100,0,0); stroke: rgb(0,100,0); stroke-width: 3px; outline-width: 6px; outline-offset: 4px; outline-color: rgb(100,100,100); opacity: 0.8; font-size: 30px; font-weight: 700;
              line-height: 30px; letter-spacing: 4px; text-shadow: 4px 8px 2px rgb(100,0,0); word-spacing: 8px; text-indent: 20px; flex-grow: 2; flex-shrink: 3; flex-basis: 100px; row-gap: 10px; column-gap: 20px; z-index: 4;
              visibility: visible; box-shadow: 10px 20px 8px 4px rgb(100,100,100); transform: translate(30px, 0px) rotate(90deg); translate: 20px 40px; rotate: 90deg; scale: 3 2; transform-origin: 100px 50px;
              filter: blur(6px); backdrop-filter: opacity(0.5); background-position: 20px 40px; background-size: 30px 50px }</style><div id=a class=x>a</div><script></script>",
        );
        assert_eq!(px(p.style("a").width), 100.0);
        p.run("document.getElementById('a').className = 'y'");
        p.after(0);
        near(px(p.style("a").width), 100.0);
        p.after(500);
        let s = p.style("a");
        for (got, want) in [
            (px(s.width), 150.0),
            (px(s.height), 60.0),
            (px(s.min_width), 20.0),
            (px(s.min_height), 5.0),
            (px(s.max_height), 600.0),
            (px(s.margin[0]), 4.0),
            (px(s.margin[1]), 3.0),
            (px(s.margin[2]), 2.0),
            (px(s.margin[3]), 10.0),
            (px(s.padding[0]), 10.0),
            (px(s.padding[1]), 1.0),
            (px(s.padding[2]), 2.0),
            (px(s.padding[3]), 3.0),
            (px(s.offset[0]), 20.0),
            (px(s.offset[1]), 10.0),
            (px(s.offset[2]), 20.0),
            (s.border_width[0], 4.0),
            (s.border_width[1], 2.0),
            (s.border_width[2], 1.0),
            (s.border_width[3], 15.0),
            (px(s.radius[0]), 5.0),
            (px(s.radius[1]), 10.0),
            (px(s.radius[2]), 15.0),
            (px(s.radius[3]), 20.0),
            (s.stroke_width, 2.0),
            (s.outline.0, 4.0),
            (s.outline.3, 2.0),
            (s.opacity, 0.5),
            (s.font_size, 20.0),
            (s.font_weight as f32, 550.0),
            (s.letter_spacing, 2.0),
            (s.word_spacing, 4.0),
            (s.text_shadow[0].0.x, 2.0),
            (s.text_shadow[0].0.y, 4.0),
            (px(s.text_indent), 10.0),
            (s.flex_grow, 1.0),
            (s.flex_shrink, 2.0),
            (px(s.flex_basis), 50.0),
            (px(s.gap.0), 5.0),
            (px(s.gap.1), 10.0),
            (px(s.fx.translate.0), 10.0),
            (px(s.fx.translate.1), 20.0),
            (s.fx.rotate, std::f32::consts::FRAC_PI_4),
            (s.fx.scale.0, 2.0),
            (s.fx.scale.1, 1.5),
            (px(s.fx.origin.0), 50.0),
            (px(s.fx.origin.1), 25.0),
            (px(s.bg.positions[0].0), 10.0),
            (px(s.bg.positions[0].1), 20.0),
        ] {
            near(got, want);
        }
        // A length on its way to a percentage is so much of each.
        let Size::Calc(len, pct) = s.max_width else { panic!("{:?}", s.max_width) };
        (near(len, 500.0), near(pct, 25.0));
        let Size::Calc(len, pct) = s.offset[3] else { panic!("{:?}", s.offset[3]) };
        (near(len, 5.0), near(pct, 25.0));
        let LineH::Px(line) = s.line_height else { panic!("{:?}", s.line_height) };
        near(line, 25.0);
        assert_eq!(s.z_index, Some(3), "whole numbers go by whole numbers, the half upwards");
        assert_eq!(s.visibility, Visibility::Visible);
        assert_eq!(s.color, Color::rgb(100, 50, 25));
        assert_eq!(s.background_color, Color { r: 255, g: 0, b: 0, a: 153 }, "half way to a fifth as solid");
        assert_eq!((s.fill, s.stroke), (Color::rgb(50, 0, 0), Color::rgb(0, 50, 0)));
        assert_eq!(s.border_color, [Some(Color::rgb(50, 100, 25)); 4]);
        assert_eq!(s.outline.2, Some(Color::rgb(50, 50, 50)));
        assert_eq!(s.box_shadow.len(), 1);
        let sh = &s.box_shadow[0];
        (near(sh.x, 5.0), near(sh.y, 10.0), near(sh.blur, 4.0), near(sh.spread, 2.0));
        assert_eq!((sh.color, sh.inset), (Color::rgb(50, 50, 50), false));
        // The second list of functions is longer: the first goes on with ones that do nothing.
        match &s.fx.transform[..] {
            [Step::Move(x, y), Step::Rotate(r)] => (near(px(*x), 20.0), near(px(*y), 0.0), near(*r, std::f32::consts::FRAC_PI_4)),
            other => panic!("{other:?}"),
        };
        match (&s.fx.filter[..], &s.fx.backdrop[..]) {
            ([Filter::Blur(b)], [Filter::Opacity(o)]) => (near(*b, 4.0), near(*o, 0.75)),
            other => panic!("{other:?}"),
        };
        match s.bg.sizes[0] {
            BgSize::Len(w, h) => (near(px(w), 20.0), near(px(h), 30.0)),
            other => panic!("{other:?}"),
        };
        // At the end everything is as the rules say, and nothing is moving any more.
        p.after(501);
        let s = p.style("a");
        assert_eq!((s.width, s.max_width, s.z_index, s.font_weight, s.color), (Size::Px(200.0), Size::Pct(50.0), Some(4), 700, Color::rgb(200, 100, 50)));
        assert_eq!(s.fx.transform, [Step::Move(Size::Px(30.0), Size::Px(0.0)), Step::Rotate(std::f32::consts::FRAC_PI_2)]);
        assert!(p.page.animate(&mut p.net, &mut p.fonts).is_none());
    }

    #[test]
    fn what_cannot_be_blended_changes_at_once() {
        let mut p = Show::of(
            "<!DOCTYPE html><style>div { transition: all 1000s linear }
            .x #a { height: auto; line-height: normal; z-index: auto; position: relative; box-shadow: inset 0 0 0 2px rgb(0,0,0); background-size: cover; transform: translate(50%, 0px); filter: blur(4px) }
            .y #a { height: 100px; line-height: 2; z-index: 3; position: relative; box-shadow: 0 0 0 2px rgb(0,0,0); background-size: contain; transform: rotate(90deg) translate(10px, 0px); filter: opacity(0.5) }
            .x #b { line-height: 1; visibility: visible; transform: rotate(90deg); filter: none; box-shadow: none; background-size: 10px auto; display: block; width: 10px }
            .y #b { line-height: 3; visibility: hidden; transform: scale(2); filter: grayscale(1) drop-shadow(10px 20px 4px rgb(100,100,100)); box-shadow: 4px 8px 2px rgb(200,100,0); background-size: 30px auto; display: inline-block; width: 30px }
            .x #c { transform: none; display: none; width: 10px } .y #c { transform: translate(100px, 50px) scale(3); display: block; width: 30px }
            .x #d { transition-property: none; width: 10px; transform: rotate(350deg) scale(1) } .y #d { transition-property: none; width: 30px; transform: scale(1) rotate(10deg) }
            .x #e { transition-property: opacity; width: 10px; opacity: 0 } .y #e { transition-property: opacity; width: 30px; opacity: 1 }</style>
            <body class=x><div id=a>a</div><div id=b>b</div><div id=c>c</div><div id=d>d</div><div id=e>e</div><script></script>",
        );
        p.run("document.body.className = 'y'");
        p.after(500);
        let a = p.style("a");
        assert_eq!((a.height, a.line_height, a.z_index), (Size::Px(100.0), LineH::Number(2.0), Some(3)));
        assert!(!a.box_shadow[0].inset, "a shadow does not move from inside the box to outside");
        assert_eq!(a.bg.sizes, [BgSize::Contain]);
        assert_eq!(a.fx.transform, [Step::Rotate(std::f32::consts::FRAC_PI_2), Step::Move(Size::Px(10.0), Size::Px(0.0))], "lists that do not match and depend on the box");
        assert_eq!(a.fx.filter, [Filter::Opacity(0.5)]);
        // What can be: numbers for line heights, lists of different lengths, a turn to a stretch by way of a matrix.
        let b = p.style("b");
        let LineH::Number(line) = b.line_height else { panic!("{:?}", b.line_height) };
        near(line, 2.0);
        assert_eq!(b.visibility, Visibility::Visible, "what is on its way to being hidden is seen until it is");
        near(px(b.width), 20.0);
        let m = b.fx.matrix(0.0, 0.0);
        let h = 1.5 * std::f32::consts::FRAC_1_SQRT_2;
        for (got, want) in m.iter().zip([h, h, -h, h, 0.0, 0.0]) {
            near(*got, want);
        }
        match &b.fx.filter[..] {
            [Filter::Colors(_, _, m), Filter::Shadow(x, y, blur, Some(c))] => {
                // Half way to grey: each colour is half itself and half its share of the light.
                (near(m[0][0], 0.5 + 0.5 * 0.2126), near(m[0][1], 0.5 * 0.7152), near(m[1][1], 0.5 + 0.5 * 0.7152), near(m[2][2], 0.5 + 0.5 * 0.0722));
                (near(*x, 5.0), near(*y, 10.0), near(*blur, 2.0));
                assert_eq!(((c.r, c.g, c.b), (127..=128).contains(&c.a)), ((100, 100, 100), true), "half as solid, and no other colour");
            }
            other => panic!("{other:?}"),
        }
        let sh = &b.box_shadow[0];
        (near(sh.x, 2.0), near(sh.y, 4.0), near(sh.blur, 1.0));
        assert_eq!(((sh.color.r, sh.color.g, sh.color.b), (127..=128).contains(&sh.color.a)), ((200, 100, 0), true));
        let [BgSize::Len(w, Size::Auto)] = b.bg.sizes[..] else { panic!("{:?}", b.bg.sizes) };
        near(px(w), 20.0);
        // What was not shown has nothing to move from; what is told not to move does not.
        let c = p.style("c");
        assert_eq!((c.width, c.fx.transform.len()), (Size::Px(30.0), 2));
        let d = p.style("d");
        assert_eq!((d.width, d.fx.transform.clone()), (Size::Px(30.0), vec![Step::Scale(1.0, 1.0), Step::Rotate(10.0f32.to_radians())]));
        let e = p.style("e");
        assert_eq!(e.width, Size::Px(30.0));
        near(e.opacity, 0.5);
        p.after(250);
        let LineH::Number(line) = p.style("b").line_height else { panic!() };
        near(line, 2.5);
        p.after(250);
        assert_eq!(p.style("b").visibility, Visibility::Hidden);
    }

    #[test]
    fn transforms_turn_the_short_way_round() {
        // Two matrices: 350 degrees to 10 degrees is twenty degrees on, through nought, not 340 back.
        let turn = |deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            Step::Matrix([c, s, -s, c, 0.0, 0.0])
        };
        let mid = mix_steps(&[turn(350.0)], &[turn(10.0)], 0.5).unwrap();
        let [Step::Matrix(m)] = mid[..] else { panic!("{mid:?}") };
        for (got, want) in m.iter().zip([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]) {
            near(*got, want);
        }
        // A matrix is a move, a turn, a stretch and a slant: each goes its own way.
        let a = [Step::Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])];
        let b = [Step::Matrix([0.0, 2.0, -4.0, 0.0, 100.0, 50.0])];
        let mid = mix_steps(&a, &b, 0.5).unwrap();
        let [Step::Matrix(m)] = mid[..] else { panic!("{mid:?}") };
        let h = std::f32::consts::FRAC_1_SQRT_2;
        for (got, want) in m.iter().zip([1.5 * h, 1.5 * h, -2.5 * h, 2.5 * h, 50.0, 25.0]) {
            near(*got, want);
        }
        assert_eq!(split(&join(&[3.0, 4.0, 0.5, 2.0, 3.0, 0.25])).map(|v| (v * 1000.0).round() / 1000.0), [3.0, 4.0, 0.5, 2.0, 3.0, 0.25]);
        // Slants and stretches by their own numbers.
        let mid = mix_steps(&[Step::Skew(0.0, 0.2), Step::Scale(1.0, 1.0)], &[Step::Skew(0.4, 0.0)], 0.5).unwrap();
        assert_eq!(mid, [Step::Skew(0.2, 0.1), Step::Scale(1.0, 1.0)]);
        assert_eq!(mix_steps(&[], &[], 0.5), Some(vec![]));
    }

    #[test]
    fn keyframes_pose_an_element_at_each_moment() {
        let mut p = Show::of(
            "<!DOCTYPE html><style>
            @keyframes slide { from { margin-left: 0px } 50% { margin-left: 100px; animation-timing-function: steps(2) } to { margin-left: 300px } }
            @keyframes grow { 50% { width: 200px } }
            @keyframes show { from { visibility: hidden; float: left } to { visibility: visible; float: right } }
            @keyframes fade { to { opacity: 0 } }
            div { width: 100px; margin-left: 20px }
            #a { animation: slide 1000s linear }
            #b { animation: grow 1000s linear }
            #c { animation: slide 1000s linear 500s backwards }
            #d { animation: slide 1000s linear -200s 1.25 reverse forwards }
            #e { animation: slide 1000s linear 2 alternate }
            #f { animation: show 1000s linear }
            #g { animation: fade 1000s linear, grow 2000s linear, missing 1s }
            #h { animation: fade 1000s ease-in infinite }
            .held #h { animation-play-state: paused }</style>
            <div id=a></div><div id=b></div><div id=c></div><div id=d></div><div id=e></div><div id=f></div><div id=g></div><div id=h></div><script></script>",
        );
        let left = |p: &Show, id: &str| px(p.style(id).margin[3]);
        let width = |p: &Show, id: &str| px(p.style(id).width);
        let ease_in = |t: f32| Ease::Cubic(0.42, 0.0, 1.0, 1.0).at(t);
        // At the beginning: what waits shows its first frame only if it fills backwards.
        about(left(&p, "a"), 0.0);
        about(left(&p, "c"), 0.0);
        // Backwards, from a fifth of the way in: in the second of the two steps from the middle frame to the last.
        about(left(&p, "d"), 200.0);
        about(width(&p, "b"), 100.0);
        p.after(200);
        about(left(&p, "a"), 40.0);
        // A frame that says nothing of a property leaves it to the element's own style at either end.
        about(width(&p, "b"), 140.0);
        about(left(&p, "c"), 0.0);
        about(left(&p, "d"), 100.0);
        about(left(&p, "e"), 40.0);
        let f = p.style("f");
        assert_eq!((f.visibility, f.float), (Visibility::Visible, crate::css::Float::Left), "what has no half way changes at the half; what is on its way to being seen is seen");
        near(p.style("g").opacity, 0.8);
        about(width(&p, "g"), 120.0);
        near(p.style("h").opacity, 1.0 - ease_in(0.2));
        p.after(500);
        // The easing of a frame holds from that frame to the next: two steps from 100 to 300.
        about(left(&p, "a"), 100.0);
        about(width(&p, "b"), 160.0);
        about(left(&p, "c"), 40.0);
        about(left(&p, "d"), 20.0);
        about(left(&p, "e"), 100.0);
        assert_eq!(p.style("f").float, crate::css::Float::Right);
        // Held where it is while paused, and on from there when let go.
        p.run("document.body.className = 'held'");
        let held = p.style("h").opacity;
        near(held, 1.0 - ease_in(0.7));
        p.after(100);
        near(p.style("h").opacity, held);
        p.run("document.body.className = ''");
        p.after(250);
        near(p.style("h").opacity, 1.0 - ease_in(0.95));
        // After a thousand seconds: over, unless there is more to come or it fills forwards.
        about(left(&p, "a"), 20.0);
        about(width(&p, "b"), 100.0);
        about(left(&p, "c"), 100.0);
        // Stopped a quarter of the way through its second round, which ran backwards too, and held there.
        about(left(&p, "d"), 200.0);
        // The second of two rounds that take turns runs back from the end.
        about(left(&p, "e"), 200.0);
        p.after(250);
        about(left(&p, "c"), 200.0);
        about(left(&p, "d"), 200.0);
        about(left(&p, "e"), 100.0);
        near(p.style("g").opacity, 1.0);
        about(width(&p, "g"), 170.0);
        p.after(1000);
        about(left(&p, "c"), 20.0);
        about(left(&p, "d"), 200.0);
        about(left(&p, "e"), 20.0);
        about(width(&p, "g"), 100.0);
    }

    #[test]
    fn a_page_that_does_not_live_shows_where_things_come_to_rest() {
        let (mut net, mut fonts) = (crate::net::Net::default(), crate::font::Fonts::new());
        let html = "<!DOCTYPE html><style>@keyframes fade { from { opacity: 0.2 } to { opacity: 0.6 } }
            #a { animation: fade 3s forwards } #b { animation: fade 3s } #c { animation: fade 3s infinite } #d { animation: fade 3s 2 alternate both }
            #e { opacity: 0.5; transition: opacity 5s } #e { opacity: 0.9 }</style><p id=a></p><p id=b></p><p id=c></p><p id=d></p><p id=e></p>";
        let page = Page::from_html(&url::Url::parse("about:blank").unwrap(), html, &mut net, &mut fonts, 800.0, 600.0);
        let opacity = |id: &str| {
            let n = page.dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| page.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap();
            page.styles.as_ref().unwrap().styles[n].as_ref().unwrap().opacity
        };
        // What ends has ended; what never ends is at its beginning.
        assert_eq!((opacity("a"), opacity("b"), opacity("c"), opacity("d"), opacity("e")), (0.6, 1.0, 0.2, 0.2, 0.9));
    }

    #[test]
    fn events_name_properties_as_style_sheets_do() {
        assert_eq!(prop_name(Prop::Opacity), "opacity");
        assert_eq!(prop_name(Prop::MarginLeft), "margin-left");
        assert_eq!(prop_name(Prop::BorderTopLeftRadius), "border-top-left-radius");
    }
}
