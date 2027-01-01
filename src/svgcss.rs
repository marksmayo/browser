//! The properties SVG adds to CSS: how shapes are stroked, where text is anchored, what clips,
//! marks and filters them. They are read from style sheets, the `style` attribute and the
//! presentation attributes alike, and go through the same cascade as everything else.

use crate::css::{ident, len_pct, parse_color, Color, Len, Prop, Tok, Val};
use crate::style::{Size, Style};
use crate::vector::{Cap, Join};
use std::rc::Rc;

/// The line in a letter that is put on the text's position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Baseline {
    Auto,
    Alphabetic,
    Middle,
    Central,
    Hanging,
    Top,
    Bottom,
    Ideographic,
    Mathematical,
}

impl Baseline {
    fn parse(k: &str) -> Option<Baseline> {
        Some(match k {
            "auto" | "baseline" | "use-script" | "no-change" | "reset-size" => Baseline::Auto,
            "alphabetic" => Baseline::Alphabetic,
            "middle" => Baseline::Middle,
            "central" => Baseline::Central,
            "hanging" => Baseline::Hanging,
            "text-before-edge" | "text-top" | "before-edge" | "top" => Baseline::Top,
            "text-after-edge" | "text-bottom" | "after-edge" | "bottom" => Baseline::Bottom,
            "ideographic" => Baseline::Ideographic,
            "mathematical" => Baseline::Mathematical,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Baseline::Auto => "auto",
            Baseline::Alphabetic => "alphabetic",
            Baseline::Middle => "middle",
            Baseline::Central => "central",
            Baseline::Hanging => "hanging",
            Baseline::Top => "text-before-edge",
            Baseline::Bottom => "text-after-edge",
            Baseline::Ideographic => "ideographic",
            Baseline::Mathematical => "mathematical",
        }
    }
    fn code(self) -> u8 {
        self as u8
    }
    fn of(code: u8) -> Baseline {
        [Baseline::Auto, Baseline::Alphabetic, Baseline::Middle, Baseline::Central, Baseline::Hanging, Baseline::Top, Baseline::Bottom, Baseline::Ideographic, Baseline::Mathematical][(code as usize).min(8)]
    }
}

/// What of a shape the pointer can touch (`pointer-events`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    /// Where it is painted, while it is visible: `auto` and `visiblePainted`.
    Painted,
    /// Its inside, painted or not.
    Fill,
    /// Its outline, painted or not.
    Stroke,
    /// Both.
    All,
}

/// The values of this module's own that a declaration can hold.
#[derive(Clone, Debug, PartialEq)]
pub enum V {
    /// Dashes and gaps.
    Dash(Rc<[Len]>),
    /// A gradient or pattern by id, and the colour to use if there is none such (`None`: the text's).
    Paint(Rc<str>, Option<Color>),
    Touch(Touch, bool),
    /// The steps of a path, as written.
    Path(Option<Rc<str>>),
}

/// What stands for `context-fill` and `context-stroke` where the ids of paints are kept: no element has such an id.
pub const CONTEXT: [&str; 2] = [" context-fill", " context-stroke"];

/// What shapes and text take from the elements around them.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub fill_opacity: f32,
    pub stroke_opacity: f32,
    pub cap: Cap,
    pub join: Join,
    pub miter: f32,
    pub dash: Rc<[Size]>,
    pub dash_offset: Size,
    /// Where text sits on its point: 0 starts there, 1 is centred on it, 2 ends there.
    pub anchor: u8,
    pub baseline: Baseline,
    pub clip_evenodd: bool,
    /// The markers at the start, the middle points and the end of a line, by id.
    pub markers: [Option<Rc<str>>; 3],
    /// The order fill (0), stroke (1) and markers (2) are painted in.
    pub order: [u8; 3],
    /// Filters reckon in linear light (`color-interpolation-filters`).
    pub linear: bool,
    pub touch: Touch,
    /// Whether what is hidden can be touched all the same (`pointer-events: all`, `fill`, `stroke`, `painted`).
    pub touch_hidden: bool,
}

/// What an element says for itself alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    pub clip_path: Option<Rc<str>>,
    pub filter: Option<Rc<str>>,
    pub stop_color: Color,
    pub stop_opacity: f32,
    pub flood_color: Color,
    pub flood_opacity: f32,
    pub lighting_color: Color,
    /// The stroke keeps its width whatever the shape is scaled by.
    pub non_scaling: bool,
    /// A mask lets through by its opacity, not its lightness.
    pub mask_alpha: bool,
    pub alignment: Baseline,
    /// How far text is raised: a length, or 1 for `sub` and 2 for `super`.
    pub shift: (u8, Size),
    /// Transforms turn about the shape's own box, not the drawing's.
    pub fill_box: bool,
    /// The geometry a style sheet gives: cx, cy, r, rx, ry, x, y.
    pub geom: [Option<Size>; 7],
    /// The path a style sheet gives.
    pub path: Option<Rc<str>>,
}

thread_local! {
    static DRAWN: Rc<Drawn> = Rc::new(Drawn {
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
        cap: Cap::Butt,
        join: Join::Miter,
        miter: 4.0,
        dash: Rc::from(Vec::new()),
        dash_offset: Size::Px(0.0),
        anchor: 0,
        baseline: Baseline::Auto,
        clip_evenodd: false,
        markers: [None, None, None],
        order: [0, 1, 2],
        linear: true,
        touch: Touch::Painted,
        touch_hidden: false,
    });
    static OWN: Rc<Own> = Rc::new(Own {
        clip_path: None,
        filter: None,
        stop_color: Color::BLACK,
        stop_opacity: 1.0,
        flood_color: Color::BLACK,
        flood_opacity: 1.0,
        lighting_color: Color::WHITE,
        non_scaling: false,
        mask_alpha: false,
        alignment: Baseline::Auto,
        shift: (0, Size::Px(0.0)),
        fill_box: false,
        geom: [None; 7],
        path: None,
    });
}

impl Drawn {
    pub fn initial() -> Rc<Drawn> {
        DRAWN.with(|d| d.clone())
    }
}

impl Own {
    pub fn initial() -> Rc<Own> {
        OWN.with(|d| d.clone())
    }
}

const GEOM: [Prop; 7] = [Prop::Cx, Prop::Cy, Prop::R, Prop::Rx, Prop::Ry, Prop::X, Prop::Y];

/// The property a name stands for, if it is one of these.
pub fn longhand(name: &str) -> Option<Prop> {
    use Prop::*;
    Some(match name {
        "fill-opacity" => FillOpacity,
        "stroke-opacity" => StrokeOpacity,
        "stroke-linecap" => StrokeLinecap,
        "stroke-linejoin" => StrokeLinejoin,
        "stroke-miterlimit" => StrokeMiterlimit,
        "stroke-dasharray" => StrokeDasharray,
        "stroke-dashoffset" => StrokeDashoffset,
        "text-anchor" => TextAnchor,
        "dominant-baseline" => DominantBaseline,
        "clip-rule" => ClipRule,
        "marker-start" => MarkerStart,
        "marker-mid" => MarkerMid,
        "marker-end" => MarkerEnd,
        "paint-order" => PaintOrder,
        "color-interpolation-filters" => ColorInterpolationFilters,
        "stop-color" => StopColor,
        "stop-opacity" => StopOpacity,
        "flood-color" => FloodColor,
        "flood-opacity" => FloodOpacity,
        "lighting-color" => LightingColor,
        "vector-effect" => VectorEffect,
        "mask-type" => MaskType,
        "alignment-baseline" => AlignmentBaseline,
        "baseline-shift" => BaselineShift,
        "transform-box" => TransformBox,
        "cx" => Cx,
        "cy" => Cy,
        "r" => R,
        "rx" => Rx,
        "ry" => Ry,
        "x" => X,
        "y" => Y,
        "d" => D,
        _ => return None,
    })
}

pub fn inherits(p: Prop) -> bool {
    use Prop::*;
    matches!(p, FillOpacity | StrokeOpacity | StrokeLinecap | StrokeLinejoin | StrokeMiterlimit | StrokeDasharray | StrokeDashoffset | TextAnchor | DominantBaseline | ClipRule | MarkerStart | MarkerMid | MarkerEnd | PaintOrder | ColorInterpolationFilters)
}

/// A number, or a percentage of one.
fn fraction(t: &Tok) -> Option<f32> {
    match t {
        Tok::Num(n, _) => Some(n.clamp(0.0, 1.0)),
        Tok::Pct(p) => Some((p / 100.0).clamp(0.0, 1.0)),
        _ => None,
    }
}

/// A length, which needs no unit here.
fn length(t: &Tok) -> Option<Len> {
    match t {
        Tok::Num(n, _) => Some(Len::Px(*n)),
        _ => len_pct(t),
    }
}

/// The id in a `url(#id)`.
fn target(t: &Tok) -> Option<Rc<str>> {
    match t {
        Tok::Url(u) => u.split_once('#').map(|(_, id)| id.into()),
        _ => None,
    }
}

/// Read a declaration of one of these properties. `None`: the name is none of them, and the
/// reader of the other properties is to have it.
pub fn parse(name: &str, v: &[&Tok], out: &mut Vec<(Prop, Val)>) -> Option<bool> {
    use Prop as P;
    let kw = ident(v[0]);
    let k = kw.as_deref().unwrap_or("");
    let single = v.len() == 1;
    let mut one = |p: Prop, val: Option<Val>| match val {
        Some(val) if single => {
            out.push((p, val));
            true
        }
        _ => false,
    };
    Some(match name {
        // In a marker: what the line that carries it is painted with.
        "fill" | "stroke" if single && matches!(k, "context-fill" | "context-stroke") => {
            out.push((if name == "fill" { P::Fill } else { P::Stroke }, Val::Svg(V::Paint(if k == "context-fill" { CONTEXT[0] } else { CONTEXT[1] }.into(), Some(Color::TRANSPARENT)))));
            true
        }
        // A paint with something to fall back on: `url(#a) red`.
        "fill" | "stroke" if v.len() == 2 => {
            let (Some(id), p) = (target(v[0]), if name == "fill" { P::Fill } else { P::Stroke }) else { return Some(false) };
            let fallback = if ident(v[1]).as_deref() == Some("none") { Some(Some(Color::TRANSPARENT)) } else { parse_color(v[1]) };
            match fallback {
                Some(c) => {
                    out.push((p, Val::Svg(V::Paint(id, c))));
                    true
                }
                None => false,
            }
        }
        "clip-path" | "-webkit-clip-path" if single && matches!(v[0], Tok::Url(_)) => one(P::Clip, target(v[0]).map(|id| Val::Url(Some(id)))),
        "filter" | "-webkit-filter" if single && matches!(v[0], Tok::Url(_)) => one(P::Filter, target(v[0]).map(|id| Val::Url(Some(id)))),
        "pointer-events" if single && !matches!(k, "auto" | "none" | "visiblepainted" | "") => one(P::PointerEvents, match k {
            "visiblefill" | "visible" => Some((Touch::Fill, false)),
            "visiblestroke" => Some((Touch::Stroke, false)),
            "painted" => Some((Touch::Painted, true)),
            "fill" => Some((Touch::Fill, true)),
            "stroke" => Some((Touch::Stroke, true)),
            "all" | "bounding-box" => Some((Touch::All, true)),
            _ => None,
        }.map(|(t, hidden)| Val::Svg(V::Touch(if k == "visible" { Touch::All } else { t }, hidden)))),
        "fill-opacity" => one(P::FillOpacity, fraction(v[0]).map(Val::Num)),
        "stroke-opacity" => one(P::StrokeOpacity, fraction(v[0]).map(Val::Num)),
        "stop-opacity" => one(P::StopOpacity, fraction(v[0]).map(Val::Num)),
        "flood-opacity" => one(P::FloodOpacity, fraction(v[0]).map(Val::Num)),
        "stroke-linecap" => one(P::StrokeLinecap, match k {
            "butt" => Some(0),
            "round" => Some(1),
            "square" => Some(2),
            _ => None,
        }.map(Val::Bits)),
        "stroke-linejoin" => one(P::StrokeLinejoin, match k {
            "miter" | "miter-clip" | "arcs" => Some(0),
            "round" => Some(1),
            "bevel" => Some(2),
            _ => None,
        }.map(Val::Bits)),
        "stroke-miterlimit" => one(P::StrokeMiterlimit, match v[0] {
            Tok::Num(n, _) if *n >= 1.0 => Some(Val::Num(*n)),
            _ => None,
        }),
        "stroke-dasharray" => {
            if single && k == "none" {
                out.push((P::StrokeDasharray, Val::Svg(V::Dash(Rc::from(Vec::new())))));
                return Some(true);
            }
            let list: Option<Vec<Len>> = v.iter().filter(|t| !matches!(t, Tok::Comma)).map(|t| length(t).filter(|l| !matches!(l, Len::Px(n) | Len::Em(n) | Len::Rem(n) | Len::Pct(n) | Len::Vw(n) | Len::Vh(n) if *n < 0.0))).collect();
            match list {
                Some(l) if !l.is_empty() => {
                    out.push((P::StrokeDasharray, Val::Svg(V::Dash(l.into()))));
                    true
                }
                _ => false,
            }
        }
        "stroke-dashoffset" => one(P::StrokeDashoffset, length(v[0]).map(Val::Len)),
        "text-anchor" => one(P::TextAnchor, match k {
            "start" => Some(0),
            "middle" => Some(1),
            "end" => Some(2),
            _ => None,
        }.map(Val::Bits)),
        "dominant-baseline" => one(P::DominantBaseline, Baseline::parse(k).map(|b| Val::Bits(b.code()))),
        "alignment-baseline" => one(P::AlignmentBaseline, Baseline::parse(k).map(|b| Val::Bits(b.code()))),
        "baseline-shift" => one(P::BaselineShift, match k {
            "baseline" => Some(Val::Bits(0)),
            "sub" => Some(Val::Bits(1)),
            "super" => Some(Val::Bits(2)),
            _ => length(v[0]).map(Val::Len),
        }),
        "clip-rule" => one(P::ClipRule, match k {
            "nonzero" => Some(Val::Bool(false)),
            "evenodd" => Some(Val::Bool(true)),
            _ => None,
        }),
        "marker-start" | "marker-mid" | "marker-end" | "marker" => {
            let val = if k == "none" { Some(Val::Url(None)) } else { target(v[0]).map(|id| Val::Url(Some(id))) };
            let (Some(val), true) = (val, single) else { return Some(false) };
            match name {
                "marker-start" => out.push((P::MarkerStart, val)),
                "marker-mid" => out.push((P::MarkerMid, val)),
                "marker-end" => out.push((P::MarkerEnd, val)),
                _ => out.extend([P::MarkerStart, P::MarkerMid, P::MarkerEnd].map(|p| (p, val.clone()))),
            }
            true
        }
        "paint-order" => {
            let mut order: Vec<u8> = Vec::new();
            for t in v {
                let i = match ident(t).as_deref() {
                    Some("normal") if single => break,
                    Some("fill") => 0,
                    Some("stroke") => 1,
                    Some("markers") => 2,
                    _ => return Some(false),
                };
                if order.contains(&i) {
                    return Some(false);
                }
                order.push(i);
            }
            // What is not named follows in its usual order.
            for i in 0..3 {
                if !order.contains(&i) {
                    order.push(i);
                }
            }
            out.push((P::PaintOrder, Val::Bits(order[0] | order[1] << 2 | order[2] << 4)));
            true
        }
        "color-interpolation-filters" => one(P::ColorInterpolationFilters, match k {
            "linearrgb" => Some(Val::Bool(true)),
            "srgb" | "auto" => Some(Val::Bool(false)),
            _ => None,
        }),
        "stop-color" => one(P::StopColor, parse_color(v[0]).map(Val::Color)),
        "flood-color" => one(P::FloodColor, parse_color(v[0]).map(Val::Color)),
        "lighting-color" => one(P::LightingColor, parse_color(v[0]).map(Val::Color)),
        "vector-effect" => one(P::VectorEffect, match k {
            "none" => Some(Val::Bool(false)),
            "non-scaling-stroke" => Some(Val::Bool(true)),
            _ => None,
        }),
        "mask-type" => one(P::MaskType, match k {
            "luminance" => Some(Val::Bool(false)),
            "alpha" => Some(Val::Bool(true)),
            _ => None,
        }),
        "transform-box" => one(P::TransformBox, match k {
            "fill-box" | "content-box" | "border-box" | "stroke-box" => Some(Val::Bool(true)),
            "view-box" => Some(Val::Bool(false)),
            _ => None,
        }),
        "d" => one(P::D, match v[0] {
            Tok::Function(f, a) if f == "path" => match a.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>()[..] {
                [Tok::Str(s)] => Some(Val::Svg(V::Path(Some(s.as_str().into())))),
                _ => None,
            },
            _ if k == "none" => Some(Val::Svg(V::Path(None))),
            _ => None,
        }),
        "cx" | "cy" | "r" | "rx" | "ry" | "x" | "y" => one(longhand(name)?, if k == "auto" { Some(Val::Len(Len::Auto)) } else { length(v[0]).map(Val::Len) }),
        _ => return None,
    })
}

/// Take a property from another style: what `inherit` and `initial` come to.
pub fn copy(st: &mut Style, from: &Style, p: Prop) {
    use Prop::*;
    if inherits(p) {
        if Rc::ptr_eq(&st.svg, &from.svg) {
            return;
        }
        let (to, from) = (Rc::make_mut(&mut st.svg), &from.svg);
        match p {
            FillOpacity => to.fill_opacity = from.fill_opacity,
            StrokeOpacity => to.stroke_opacity = from.stroke_opacity,
            StrokeLinecap => to.cap = from.cap,
            StrokeLinejoin => to.join = from.join,
            StrokeMiterlimit => to.miter = from.miter,
            StrokeDasharray => to.dash = from.dash.clone(),
            StrokeDashoffset => to.dash_offset = from.dash_offset,
            TextAnchor => to.anchor = from.anchor,
            DominantBaseline => to.baseline = from.baseline,
            ClipRule => to.clip_evenodd = from.clip_evenodd,
            MarkerStart => to.markers[0] = from.markers[0].clone(),
            MarkerMid => to.markers[1] = from.markers[1].clone(),
            MarkerEnd => to.markers[2] = from.markers[2].clone(),
            PaintOrder => to.order = from.order,
            ColorInterpolationFilters => to.linear = from.linear,
            _ => {}
        }
        return;
    }
    if Rc::ptr_eq(&st.svg_own, &from.svg_own) {
        return;
    }
    let (to, from) = (Rc::make_mut(&mut st.svg_own), &from.svg_own);
    match p {
        StopColor => to.stop_color = from.stop_color,
        StopOpacity => to.stop_opacity = from.stop_opacity,
        FloodColor => to.flood_color = from.flood_color,
        FloodOpacity => to.flood_opacity = from.flood_opacity,
        LightingColor => to.lighting_color = from.lighting_color,
        VectorEffect => to.non_scaling = from.non_scaling,
        MaskType => to.mask_alpha = from.mask_alpha,
        AlignmentBaseline => to.alignment = from.alignment,
        BaselineShift => to.shift = from.shift,
        TransformBox => to.fill_box = from.fill_box,
        Clip => to.clip_path = from.clip_path.clone(),
        Filter => to.filter = from.filter.clone(),
        D => to.path = from.path.clone(),
        Cx | Cy | R | Rx | Ry | X | Y => {
            let i = GEOM.iter().position(|g| *g == p).unwrap_or(0);
            to.geom[i] = from.geom[i];
        }
        _ => {}
    }
}

/// Give a style what a declaration says. `size` turns a length into pixels or a percentage.
/// Answers whether the declaration was one for here.
pub fn apply(st: &mut Style, p: Prop, v: &Val, size: &dyn Fn(&Len) -> Size) -> bool {
    use Prop as P;
    let drawn = |st: &mut Style, f: &dyn Fn(&mut Drawn)| f(Rc::make_mut(&mut st.svg));
    let own = |st: &mut Style, f: &dyn Fn(&mut Own)| f(Rc::make_mut(&mut st.svg_own));
    match (p, v) {
        (P::Fill | P::Stroke, Val::Svg(V::Paint(id, c))) => {
            let i = (p == P::Stroke) as usize;
            st.servers[i] = Some(id.clone());
            let c = c.unwrap_or(st.color);
            if i == 0 { st.fill = c } else { st.stroke = c }
        }
        (P::Clip, Val::Url(u)) => {
            st.clip = None;
            own(st, &|o| o.clip_path = u.clone());
        }
        (P::Filter, Val::Url(u)) => {
            if !st.fx.filter.is_empty() {
                Rc::make_mut(&mut st.fx).filter.clear();
            }
            own(st, &|o| o.filter = u.clone());
        }
        (P::PointerEvents, Val::Svg(V::Touch(t, hidden))) => {
            st.pointer_events = true;
            drawn(st, &|d| (d.touch, d.touch_hidden) = (*t, *hidden));
        }
        (P::FillOpacity, Val::Num(n)) => drawn(st, &|d| d.fill_opacity = *n),
        (P::StrokeOpacity, Val::Num(n)) => drawn(st, &|d| d.stroke_opacity = *n),
        (P::StrokeLinecap, Val::Bits(b)) => drawn(st, &|d| d.cap = [Cap::Butt, Cap::Round, Cap::Square][(*b as usize).min(2)]),
        (P::StrokeLinejoin, Val::Bits(b)) => drawn(st, &|d| d.join = [Join::Miter, Join::Round, Join::Bevel][(*b as usize).min(2)]),
        (P::StrokeMiterlimit, Val::Num(n)) => drawn(st, &|d| d.miter = *n),
        (P::StrokeDasharray, Val::Svg(V::Dash(list))) => {
            let list: Rc<[Size]> = list.iter().map(size).collect();
            drawn(st, &|d| d.dash = list.clone());
        }
        (P::StrokeDashoffset, Val::Len(l)) => {
            let l = size(l);
            drawn(st, &|d| d.dash_offset = l);
        }
        (P::TextAnchor, Val::Bits(b)) => drawn(st, &|d| d.anchor = *b),
        (P::DominantBaseline, Val::Bits(b)) => drawn(st, &|d| d.baseline = Baseline::of(*b)),
        (P::ClipRule, Val::Bool(b)) => drawn(st, &|d| d.clip_evenodd = *b),
        (P::MarkerStart, Val::Url(u)) => drawn(st, &|d| d.markers[0] = u.clone()),
        (P::MarkerMid, Val::Url(u)) => drawn(st, &|d| d.markers[1] = u.clone()),
        (P::MarkerEnd, Val::Url(u)) => drawn(st, &|d| d.markers[2] = u.clone()),
        (P::PaintOrder, Val::Bits(b)) => drawn(st, &|d| d.order = [b & 3, b >> 2 & 3, b >> 4 & 3]),
        (P::ColorInterpolationFilters, Val::Bool(b)) => drawn(st, &|d| d.linear = *b),
        (P::StopColor, Val::Color(c)) => {
            let c = c.unwrap_or(st.color);
            own(st, &|o| o.stop_color = c);
        }
        (P::FloodColor, Val::Color(c)) => {
            let c = c.unwrap_or(st.color);
            own(st, &|o| o.flood_color = c);
        }
        (P::LightingColor, Val::Color(c)) => {
            let c = c.unwrap_or(st.color);
            own(st, &|o| o.lighting_color = c);
        }
        (P::D, Val::Svg(V::Path(d))) => own(st, &|o| o.path = Some(d.clone().unwrap_or_else(|| "".into()))),
        (P::StopOpacity, Val::Num(n)) => own(st, &|o| o.stop_opacity = *n),
        (P::FloodOpacity, Val::Num(n)) => own(st, &|o| o.flood_opacity = *n),
        (P::VectorEffect, Val::Bool(b)) => own(st, &|o| o.non_scaling = *b),
        (P::MaskType, Val::Bool(b)) => own(st, &|o| o.mask_alpha = *b),
        (P::AlignmentBaseline, Val::Bits(b)) => own(st, &|o| o.alignment = Baseline::of(*b)),
        (P::BaselineShift, Val::Bits(b)) => own(st, &|o| o.shift = (*b, Size::Px(0.0))),
        (P::BaselineShift, Val::Len(l)) => {
            let l = size(l);
            own(st, &|o| o.shift = (0, l));
        }
        (P::TransformBox, Val::Bool(b)) => own(st, &|o| o.fill_box = *b),
        (P::Cx | P::Cy | P::R | P::Rx | P::Ry | P::X | P::Y, Val::Len(l)) => {
            let (i, l) = (GEOM.iter().position(|g| *g == p).unwrap_or(0), size(l));
            own(st, &|o| o.geom[i] = Some(l));
        }
        _ => return false,
    }
    true
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix_size(a: Size, b: Size, t: f32) -> Option<Size> {
    match (a, b) {
        (Size::Px(x), Size::Px(y)) => Some(Size::Px(mix(x, y, t))),
        (Size::Pct(x), Size::Pct(y)) => Some(Size::Pct(mix(x, y, t))),
        _ => None,
    }
}

/// A property part of the way from one style to another. Answers whether there is such a way.
pub fn between(a: &Style, b: &Style, t: f32, p: Prop, out: &mut Style) -> bool {
    use Prop as P;
    let unit = |v: f32| v.clamp(0.0, 1.0);
    match p {
        P::FillOpacity => Rc::make_mut(&mut out.svg).fill_opacity = unit(mix(a.svg.fill_opacity, b.svg.fill_opacity, t)),
        P::StrokeOpacity => Rc::make_mut(&mut out.svg).stroke_opacity = unit(mix(a.svg.stroke_opacity, b.svg.stroke_opacity, t)),
        P::StrokeMiterlimit => Rc::make_mut(&mut out.svg).miter = mix(a.svg.miter, b.svg.miter, t).max(1.0),
        P::StrokeDashoffset => match mix_size(a.svg.dash_offset, b.svg.dash_offset, t) {
            Some(v) => Rc::make_mut(&mut out.svg).dash_offset = v,
            None => return false,
        },
        P::StrokeDasharray => {
            // Lists of different lengths are each gone through until they come out even.
            let (x, y) = (&a.svg.dash, &b.svg.dash);
            if x.is_empty() || y.is_empty() {
                return false;
            }
            let n = if x.len() == y.len() { x.len() } else { x.len() * y.len() };
            let list: Option<Vec<Size>> = (0..n.min(64)).map(|i| mix_size(x[i % x.len()], y[i % y.len()], t)).collect();
            match list {
                Some(l) => Rc::make_mut(&mut out.svg).dash = l.into(),
                None => return false,
            }
        }
        P::StopColor => Rc::make_mut(&mut out.svg_own).stop_color = crate::anim::mix_color(a.svg_own.stop_color, b.svg_own.stop_color, t),
        P::FloodColor => Rc::make_mut(&mut out.svg_own).flood_color = crate::anim::mix_color(a.svg_own.flood_color, b.svg_own.flood_color, t),
        P::StopOpacity => Rc::make_mut(&mut out.svg_own).stop_opacity = unit(mix(a.svg_own.stop_opacity, b.svg_own.stop_opacity, t)),
        P::FloodOpacity => Rc::make_mut(&mut out.svg_own).flood_opacity = unit(mix(a.svg_own.flood_opacity, b.svg_own.flood_opacity, t)),
        P::D => match (&a.svg_own.path, &b.svg_own.path) {
            (Some(x), Some(y)) => match crate::smil::mix_paths(x, y, t) {
                Some(d) => Rc::make_mut(&mut out.svg_own).path = Some(d.as_str().into()),
                None => return false,
            },
            _ => return false,
        },
        P::Cx | P::Cy | P::R | P::Rx | P::Ry | P::X | P::Y => {
            let i = GEOM.iter().position(|g| *g == p).unwrap_or(0);
            match (a.svg_own.geom[i], b.svg_own.geom[i]) {
                (Some(x), Some(y)) => match mix_size(x, y, t) {
                    Some(v) => Rc::make_mut(&mut out.svg_own).geom[i] = Some(v),
                    None => return false,
                },
                _ => return false,
            }
        }
        _ => return false,
    }
    true
}

fn number(v: f32) -> String {
    let r = (v * 10000.0).round() / 10000.0;
    format!("{r}")
}

fn length_text(s: Size) -> String {
    match s {
        Size::Px(v) => format!("{}px", number(v)),
        Size::Pct(v) => format!("{}%", number(v)),
        Size::Calc(px, pct) => format!("calc({}% + {}px)", number(pct), number(px)),
        _ => "auto".to_string(),
    }
}

/// A path written the way `getComputedStyle` has it: every step named by a capital, with places
/// counted from the drawing's corner, and every number apart from the next.
fn path_text(d: &str) -> String {
    let (b, mut i) = (d.as_bytes(), 0);
    let mut out: Vec<String> = Vec::new();
    let (mut step, mut nums): (u8, Vec<f32>) = (0, Vec::new());
    // Where the pen is, and where the line it is drawing began.
    let (mut at, mut start) = ([0.0f32; 2], [0.0f32; 2]);
    while i < b.len() {
        let from = i;
        let digit = |k: usize| b.get(k).is_some_and(|c| c.is_ascii_digit());
        i += 1;
        if b[from].is_ascii_alphabetic() {
            if !nums.is_empty() {
                break;
            }
            step = b[from];
            if step.eq_ignore_ascii_case(&b'z') {
                out.push("Z".to_string());
                at = start;
            }
            continue;
        }
        // The flags of an arc are one digit each, with nothing between them.
        if !(step.eq_ignore_ascii_case(&b'a') && matches!(nums.len(), 3 | 4) && digit(from)) {
            if !digit(from) && !matches!(b[from], b'.' | b'-' | b'+') {
                continue;
            }
            let mut dot = b[from] == b'.';
            while digit(i) || (b.get(i) == Some(&b'.') && !dot) {
                dot |= b[i] == b'.';
                i += 1;
            }
            if matches!(b.get(i), Some(b'e' | b'E')) && (digit(i + 1) || (matches!(b.get(i + 1), Some(b'-' | b'+')) && digit(i + 2))) {
                i += 2;
                while digit(i) {
                    i += 1;
                }
            }
        }
        let Ok(n) = d[from..i].parse::<f32>() else { break };
        nums.push(n);
        let (kind, near) = (step.to_ascii_uppercase(), step.is_ascii_lowercase());
        let wants = match kind {
            b'M' | b'L' | b'T' => 2,
            b'H' | b'V' => 1,
            b'S' | b'Q' => 4,
            b'C' => 6,
            b'A' => 7,
            _ => break,
        };
        if nums.len() < wants {
            continue;
        }
        for (k, v) in nums.iter_mut().enumerate().filter(|(k, _)| near && (kind != b'A' || *k > 4)) {
            *v += at[if kind == b'V' { 1 } else if kind == b'A' { k - 5 } else { k % 2 }];
        }
        match kind {
            b'H' => at[0] = nums[0],
            b'V' => at[1] = nums[0],
            _ => at = [nums[wants - 2], nums[wants - 1]],
        }
        out.push((kind as char).to_string());
        out.extend(nums.drain(..).map(number));
        if kind == b'M' {
            start = at;
            // Further places after a move are lines.
            step = if near { b'l' } else { b'L' };
        }
    }
    format!("path(\"{}\")", out.join(" "))
}

/// What `getComputedStyle` says of the place or size of a shape whose attributes give it, where no
/// style sheet says otherwise.
pub fn by_attribute(st: &Style, e: &crate::dom::Element, prop: &str) -> Option<String> {
    let of = match prop {
        "cx" | "cy" => &["circle", "ellipse"][..],
        "r" => &["circle"],
        "rx" | "ry" => &["ellipse", "rect"],
        "x" | "y" => &["svg", "rect", "image", "foreignObject", "use"],
        "d" => &["path"],
        _ => return None,
    };
    if !of.iter().any(|t| e.tag.eq_ignore_ascii_case(t)) {
        return None;
    }
    let value = e.attr(prop)?;
    if prop == "d" {
        return (st.svg_own.path.is_none() && !value.trim().is_empty()).then(|| path_text(value));
    }
    let i = GEOM.iter().position(|g| longhand(prop) == Some(*g))?;
    if st.svg_own.geom[i].is_some() {
        return None;
    }
    match length(crate::css::tokenize(value.trim()).first()?)? {
        Len::Px(v) => Some(length_text(Size::Px(v))),
        Len::Pct(v) => Some(length_text(Size::Pct(v))),
        Len::Em(v) => Some(length_text(Size::Px(v * st.font_size))),
        _ => None,
    }
}

fn url_text(u: &Option<Rc<str>>) -> String {
    u.as_ref().map_or("none".to_string(), |id| if id.starts_with(' ') { id.trim().to_string() } else { format!("url(\"#{id}\")") })
}

/// What `getComputedStyle` says of one of these properties.
pub fn computed(st: &Style, name: &str) -> Option<String> {
    let (d, o) = (&st.svg, &st.svg_own);
    Some(match name {
        "fill-opacity" => number(d.fill_opacity),
        "stroke-opacity" => number(d.stroke_opacity),
        "stroke-linecap" => match d.cap {
            Cap::Butt => "butt",
            Cap::Round => "round",
            Cap::Square => "square",
        }.to_string(),
        "stroke-linejoin" => match d.join {
            Join::Miter => "miter",
            Join::Round => "round",
            Join::Bevel => "bevel",
        }.to_string(),
        "stroke-miterlimit" => number(d.miter),
        "stroke-dasharray" => if d.dash.is_empty() { "none".to_string() } else { d.dash.iter().map(|s| length_text(*s)).collect::<Vec<_>>().join(", ") },
        "stroke-dashoffset" => length_text(d.dash_offset),
        "text-anchor" => ["start", "middle", "end"][(d.anchor as usize).min(2)].to_string(),
        "dominant-baseline" => d.baseline.name().to_string(),
        "alignment-baseline" => if o.alignment == Baseline::Auto { "baseline".to_string() } else { o.alignment.name().to_string() },
        "baseline-shift" => match o.shift {
            (1, _) => "sub".to_string(),
            (2, _) => "super".to_string(),
            (_, l) => length_text(l),
        },
        "clip-rule" => if d.clip_evenodd { "evenodd" } else { "nonzero" }.to_string(),
        "fill-rule" => if st.fill_evenodd { "evenodd" } else { "nonzero" }.to_string(),
        "marker-start" => url_text(&d.markers[0]),
        "marker-mid" => url_text(&d.markers[1]),
        "marker-end" => url_text(&d.markers[2]),
        "paint-order" => if d.order == [0, 1, 2] { "normal".to_string() } else {
            // As short as it can be: the last two need no mention if they are in their usual order.
            let named = if d.order[1] < d.order[2] { 1 } else { 2 };
            d.order[..named].iter().map(|i| ["fill", "stroke", "markers"][(*i as usize).min(2)]).collect::<Vec<_>>().join(" ")
        },
        "color-interpolation-filters" => if d.linear { "linearrgb" } else { "srgb" }.to_string(),
        "stop-color" => crate::computed::color(o.stop_color),
        "flood-color" => crate::computed::color(o.flood_color),
        "lighting-color" => crate::computed::color(o.lighting_color),
        "stop-opacity" => number(o.stop_opacity),
        "flood-opacity" => number(o.flood_opacity),
        "vector-effect" => if o.non_scaling { "non-scaling-stroke" } else { "none" }.to_string(),
        "mask-type" => if o.mask_alpha { "alpha" } else { "luminance" }.to_string(),
        "transform-box" => if o.fill_box { "fill-box" } else { "view-box" }.to_string(),
        "d" => o.path.as_ref().filter(|d| !d.is_empty()).map_or("none".to_string(), |d| path_text(d)),
        "clip-path" if o.clip_path.is_some() => url_text(&o.clip_path),
        "filter" if o.filter.is_some() => url_text(&o.filter),
        "fill" if st.servers[0].is_some() => url_text(&st.servers[0]),
        "stroke" if st.servers[1].is_some() => url_text(&st.servers[1]),
        "cx" | "cy" | "r" | "rx" | "ry" | "x" | "y" => {
            let i = GEOM.iter().position(|g| longhand(name) == Some(*g))?;
            o.geom[i].map_or(if matches!(name, "rx" | "ry") { "auto".to_string() } else { "0px".to_string() }, length_text)
        }
        _ => return None,
    })
}

/// What a presentation attribute of an SVG element declares. Sizes need no unit there.
pub fn hint(name: &str, value: &str, out: &mut Vec<(Prop, Val)>) {
    use crate::css::{parse_declaration, tokenize};
    match name {
        "fill" | "stroke" | "stroke-width" | "fill-rule" | "opacity" | "color" | "display" | "visibility" | "font-family" | "font-weight" | "font-style" | "fill-opacity" | "stroke-opacity"
        | "stroke-linecap" | "stroke-linejoin" | "stroke-miterlimit" | "stroke-dasharray" | "stroke-dashoffset" | "text-anchor" | "dominant-baseline" | "alignment-baseline" | "clip-rule"
        | "clip-path" | "mask" | "filter" | "marker-start" | "marker-mid" | "marker-end" | "paint-order" | "color-interpolation-filters" | "stop-color" | "stop-opacity" | "flood-color"
        | "flood-opacity" | "lighting-color" | "vector-effect" | "mask-type" | "text-decoration" | "pointer-events" | "cursor" | "overflow" | "transform-origin" => {
            parse_declaration(name, &tokenize(value), out);
        }
        "font-size" | "letter-spacing" | "word-spacing" | "baseline-shift" => {
            let v = value.trim();
            if v.parse::<f32>().is_ok() {
                parse_declaration(name, &tokenize(&format!("{v}px")), out);
            } else {
                parse_declaration(name, &tokenize(v), out);
            }
        }
        "transform" => {
            let m = crate::svg::transform(value);
            if m != crate::vector::Mat::ID {
                out.push((Prop::Transform, Val::Transform([crate::effects::Step::Matrix([m.a, m.b, m.c, m.d, m.e, m.f])].into())));
            }
        }
        _ => {}
    }
}
