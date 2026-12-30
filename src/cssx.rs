//! Newer CSS value machinery: `calc()` and the other math functions, custom properties and
//! `var()` substitution, the wide-gamut colour functions, and `@supports` conditions.

use crate::css::{parse_color, parse_declaration, Color, Len, Tok};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

// ───────────────────────────── calc ─────────────────────────────

/// A length as a sum of units: everything `calc()` can produce without knowing the layout.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Calc {
    pub num: f32,
    pub px: f32,
    pub em: f32,
    pub rem: f32,
    pub pct: f32,
    pub vw: f32,
    pub vh: f32,
}

impl Calc {
    fn parts(&self) -> [f32; 7] {
        [self.num, self.px, self.em, self.rem, self.pct, self.vw, self.vh]
    }
    fn from_parts(p: [f32; 7]) -> Calc {
        Calc { num: p[0], px: p[1], em: p[2], rem: p[3], pct: p[4], vw: p[5], vh: p[6] }
    }
    /// A plain number, with no unit anywhere.
    pub fn is_num(&self) -> bool {
        self.parts()[1..].iter().all(|v| *v == 0.0)
    }
    fn scale(&self, k: f32) -> Calc {
        Calc::from_parts(self.parts().map(|v| v * k))
    }
    fn add(&self, o: &Calc, sign: f32) -> Calc {
        let (a, b) = (self.parts(), o.parts());
        Calc::from_parts(std::array::from_fn(|i| a[i] + sign * b[i]))
    }
    /// A rough size in pixels, for comparing the arguments of min(), max() and clamp().
    fn estimate(&self) -> f32 {
        let (vw, vh) = crate::css::media_viewport();
        self.num + self.px + (self.em + self.rem) * 16.0 + self.vw * vw / 100.0 + self.vh * vh / 100.0
    }
}

thread_local! {
    static CALCS: RefCell<(Vec<Calc>, HashMap<[u32; 7], u32>)> = RefCell::new((Vec::new(), HashMap::new()));
}

fn intern(c: Calc) -> u32 {
    CALCS.with(|cell| {
        let mut cell = cell.borrow_mut();
        let key = c.parts().map(f32::to_bits);
        if let Some(i) = cell.1.get(&key) {
            return *i;
        }
        let i = cell.0.len() as u32;
        cell.0.push(c);
        cell.1.insert(key, i);
        i
    })
}

/// A distance measured back from the far end: 100% less it.
pub fn from_end(l: Len) -> Len {
    let mut c = match l {
        Len::Px(v) => Calc { px: v, ..Calc::default() },
        Len::Em(v) => Calc { em: v, ..Calc::default() },
        Len::Rem(v) => Calc { rem: v, ..Calc::default() },
        Len::Pct(v) => return Len::Pct(100.0 - v),
        Len::Vw(v) => Calc { vw: v, ..Calc::default() },
        Len::Vh(v) => Calc { vh: v, ..Calc::default() },
        Len::Calc(i) => calc_get(i),
        Len::Auto => return Len::Pct(100.0),
    }
    .scale(-1.0);
    c.pct += 100.0;
    Len::Calc(intern(c))
}

/// The expression behind a `Len::Calc`.
pub fn calc_get(i: u32) -> Calc {
    CALCS.with(|cell| cell.borrow().0.get(i as usize).copied().unwrap_or_default())
}

pub fn is_math(name: &str) -> bool {
    matches!(name, "calc" | "min" | "max" | "clamp" | "-webkit-calc")
}

fn unit(t: &Tok) -> Option<Calc> {
    let mut c = Calc::default();
    match t {
        Tok::Num(v, _) => c.num = *v,
        Tok::Pct(v) => c.pct = *v,
        Tok::Dim(v, u) => match u.to_ascii_lowercase().as_str() {
            "px" => c.px = *v,
            "em" => c.em = *v,
            "ex" | "ch" => c.em = *v * 0.5,
            "rem" => c.rem = *v,
            "lh" => c.em = *v * 1.2,
            "pt" => c.px = *v * 96.0 / 72.0,
            "pc" => c.px = *v * 16.0,
            "in" => c.px = *v * 96.0,
            "cm" => c.px = *v * 96.0 / 2.54,
            "mm" => c.px = *v * 96.0 / 25.4,
            "q" => c.px = *v * 96.0 / 101.6,
            "vw" | "svw" | "lvw" | "dvw" | "vi" => c.vw = *v,
            "vh" | "svh" | "lvh" | "dvh" | "vb" => c.vh = *v,
            "vmin" => {
                let (w, h) = crate::css::media_viewport();
                if w < h { c.vw = *v } else { c.vh = *v }
            }
            "vmax" => {
                let (w, h) = crate::css::media_viewport();
                if w > h { c.vw = *v } else { c.vh = *v }
            }
            _ => return None,
        },
        Tok::Ident(s) => match s.to_ascii_lowercase().as_str() {
            "infinity" => c.num = 1.0e7,
            "-infinity" => c.num = -1.0e7,
            "pi" => c.num = std::f32::consts::PI,
            "e" => c.num = std::f32::consts::E,
            _ => return None,
        },
        Tok::Paren(inner) => return sum(inner),
        Tok::Function(name, args) => return math(name, args),
        _ => return None,
    }
    Some(c)
}

fn product(v: &[&Tok], i: &mut usize) -> Option<Calc> {
    let mut acc = unit(v.get(*i)?)?;
    *i += 1;
    while let Some(Tok::Delim(op @ ('*' | '/'))) = v.get(*i) {
        let rhs = unit(v.get(*i + 1)?)?;
        *i += 2;
        acc = if *op == '*' {
            if rhs.is_num() {
                acc.scale(rhs.num)
            } else if acc.is_num() {
                rhs.scale(acc.num)
            } else {
                return None;
            }
        } else {
            if !rhs.is_num() || rhs.num == 0.0 {
                return None;
            }
            acc.scale(1.0 / rhs.num)
        };
    }
    Some(acc)
}

fn sum(toks: &[Tok]) -> Option<Calc> {
    let v: Vec<&Tok> = toks.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
    let mut i = 0;
    let mut acc = product(&v, &mut i)?;
    while i < v.len() {
        let sign = match v[i] {
            Tok::Delim('+') => 1.0,
            Tok::Delim('-') => -1.0,
            _ => return None,
        };
        i += 1;
        acc = acc.add(&product(&v, &mut i)?, sign);
    }
    Some(acc)
}

/// Evaluate calc(), min(), max() or clamp().
pub fn math(name: &str, args: &[Tok]) -> Option<Calc> {
    let name = name.to_ascii_lowercase();
    if name == "calc" || name == "-webkit-calc" {
        return sum(args);
    }
    let parts: Vec<Calc> = args.split(|t| matches!(t, Tok::Comma)).map(sum).collect::<Option<_>>()?;
    // Percentages are unknown until layout: the comparison is made among the other arguments.
    let pick = |list: &[Calc], smallest: bool| -> Option<Calc> {
        let known: Vec<&Calc> = list.iter().filter(|c| c.pct == 0.0).collect();
        let pool: Vec<&Calc> = if known.is_empty() { list.iter().collect() } else { known };
        pool.into_iter()
            .copied()
            .reduce(|a, b| if (b.estimate() < a.estimate()) == smallest { b } else { a })
    };
    match name.as_str() {
        "min" => pick(&parts, true),
        "max" => pick(&parts, false),
        "clamp" if parts.len() == 3 => {
            let upper = pick(&[parts[1], parts[2]], true)?;
            pick(&[parts[0], upper], false)
        }
        _ => None,
    }
}

/// A math function as a length.
pub fn math_len(name: &str, args: &[Tok]) -> Option<Len> {
    let c = math(name, args)?;
    let p = c.parts();
    let set: Vec<usize> = (1..7).filter(|&i| p[i] != 0.0).collect();
    Some(match set.as_slice() {
        [] if c.num == 0.0 => Len::Px(0.0),
        [] => return None,
        [1] => Len::Px(c.px),
        [2] => Len::Em(c.em),
        [3] => Len::Rem(c.rem),
        [4] => Len::Pct(c.pct),
        [5] => Len::Vw(c.vw),
        [6] => Len::Vh(c.vh),
        _ => Len::Calc(intern(Calc { num: 0.0, ..c })),
    })
}

fn needs_simplify(toks: &[Tok]) -> bool {
    toks.iter().any(|t| match t {
        Tok::Function(name, args) => is_math(name) || name == "env" || needs_simplify(args),
        _ => false,
    })
}

/// Replace math functions that come to a plain number, pixel length or percentage by that
/// token, so every property parser accepts them; `env()` becomes its fallback.
pub fn simplify(toks: &[Tok]) -> Option<Vec<Tok>> {
    if !needs_simplify(toks) {
        return None;
    }
    let mut out = Vec::with_capacity(toks.len());
    for t in toks {
        match t {
            Tok::Function(name, args) if is_math(name) => match math(name, args) {
                Some(c) if c.is_num() => out.push(Tok::Num(c.num, c.num.fract() == 0.0)),
                Some(c) if c == (Calc { px: c.px, ..Calc::default() }) => out.push(Tok::Dim(c.px, "px".into())),
                Some(c) if c == (Calc { pct: c.pct, ..Calc::default() }) => out.push(Tok::Pct(c.pct)),
                _ => out.push(t.clone()),
            },
            Tok::Function(name, args) if name == "env" => match args.iter().position(|t| matches!(t, Tok::Comma)) {
                Some(comma) => out.extend(simplify(&args[comma + 1..]).unwrap_or_else(|| args[comma + 1..].to_vec())),
                None => out.push(Tok::Dim(0.0, "px".into())),
            },
            Tok::Function(name, args) => out.push(Tok::Function(name.clone(), simplify(args).unwrap_or_else(|| args.clone()))),
            other => out.push(other.clone()),
        }
    }
    Some(out)
}

// ───────────────────────────── custom properties ─────────────────────────────

pub type Vars = HashMap<Rc<str>, Rc<[Tok]>>;

pub fn has_var(toks: &[Tok]) -> bool {
    toks.iter().any(|t| match t {
        Tok::Function(name, args) => name == "var" || has_var(args),
        Tok::Paren(inner) | Tok::Square(inner) => has_var(inner),
        _ => false,
    })
}

fn trim(toks: &[Tok]) -> &[Tok] {
    let mut a = 0;
    let mut b = toks.len();
    while a < b && matches!(toks[a], Tok::Ws) {
        a += 1;
    }
    while b > a && matches!(toks[b - 1], Tok::Ws) {
        b -= 1;
    }
    &toks[a..b]
}

/// Replace every `var()` by the value of its custom property, or by its fallback.
/// `None` means the declaration is invalid at computed-value time.
pub fn substitute(toks: &[Tok], vars: &Vars, depth: u32, out: &mut Vec<Tok>) -> Option<()> {
    if depth > 24 || out.len() > 20_000 {
        return None;
    }
    for t in toks {
        match t {
            Tok::Function(name, args) if name == "var" => {
                let args = trim(args);
                let Some(Tok::Ident(var)) = args.first() else { return None };
                let fallback = args.iter().position(|t| matches!(t, Tok::Comma)).map(|c| &args[c + 1..]);
                match vars.get(var.as_str()) {
                    Some(value) => {
                        let start = out.len();
                        // A value that cannot be resolved itself falls back like a missing one.
                        if substitute(value, vars, depth + 1, out).is_none() {
                            out.truncate(start);
                            substitute(fallback?, vars, depth + 1, out)?;
                        }
                    }
                    None => substitute(fallback?, vars, depth + 1, out)?,
                }
            }
            Tok::Function(name, args) => {
                let mut inner = Vec::with_capacity(args.len());
                substitute(args, vars, depth, &mut inner)?;
                out.push(Tok::Function(name.clone(), inner));
            }
            Tok::Paren(inner) if has_var(inner) => {
                let mut v = Vec::with_capacity(inner.len());
                substitute(inner, vars, depth, &mut v)?;
                out.push(Tok::Paren(v));
            }
            other => out.push(other.clone()),
        }
    }
    Some(())
}

// ───────────────────────────── colours ─────────────────────────────

fn to8(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}
fn gamma(v: f32) -> f32 {
    if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.max(0.0).powf(1.0 / 2.4) - 0.055 }
}
fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn oklab_to_color(l: f32, a: f32, b: f32, alpha: f32) -> Color {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    Color { r: to8(gamma(r)), g: to8(gamma(g)), b: to8(gamma(bl)), a: to8(alpha) }
}

fn color_to_oklab(c: Color) -> [f32; 3] {
    let (r, g, b) = (linear(c.r as f32 / 255.0), linear(c.g as f32 / 255.0), linear(c.b as f32 / 255.0));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn lab_to_color(l: f32, a: f32, b: f32, alpha: f32) -> Color {
    // CIE Lab (D50) to XYZ, adapted to D65, then to sRGB.
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let f = |t: f32| if t * t * t > 216.0 / 24389.0 { t * t * t } else { (116.0 * t - 16.0) / (24389.0 / 27.0) };
    let (x, y, z) = (f(fx) * 0.964_22, if l > 8.0 { fy * fy * fy } else { l / (24389.0 / 27.0) }, f(fz) * 0.825_21);
    let (x, y, z) = (
        0.955_473_4 * x - 0.023_098_45 * y + 0.063_259_24 * z,
        -0.028_369_71 * x + 1.009_995_4 * y + 0.021_041_44 * z,
        0.012_314_014 * x - 0.020_507_65 * y + 1.330_365_9 * z,
    );
    let r = 3.240_97 * x - 1.537_383_2 * y - 0.498_610_76 * z;
    let g = -0.969_243_65 * x + 1.875_967_5 * y + 0.041_555_06 * z;
    let bl = 0.055_630_08 * x - 0.203_976_96 * y + 1.056_971_5 * z;
    Color { r: to8(gamma(r)), g: to8(gamma(g)), b: to8(gamma(bl)), a: to8(alpha) }
}

/// A component: a number, a percentage of `full`, or `none`.
fn comp(t: &Tok, full: f32) -> Option<f32> {
    match t {
        Tok::Num(v, _) => Some(*v),
        Tok::Pct(v) => Some(*v / 100.0 * full),
        Tok::Ident(s) if s.eq_ignore_ascii_case("none") => Some(0.0),
        _ => None,
    }
}
fn hue(t: &Tok) -> Option<f32> {
    match t {
        Tok::Num(v, _) => Some(*v),
        Tok::Dim(v, u) => Some(match u.to_ascii_lowercase().as_str() {
            "deg" => *v,
            "rad" => v.to_degrees(),
            "grad" => *v * 0.9,
            "turn" => *v * 360.0,
            _ => return None,
        }),
        Tok::Ident(s) if s.eq_ignore_ascii_case("none") => Some(0.0),
        _ => None,
    }
}

/// The colour functions `parse_color` does not know: oklch, oklab, lab, lch, hwb, color() and color-mix().
pub fn color_function(name: &str, args: &[Tok]) -> Option<Color> {
    if name == "color-mix" {
        return color_mix(args);
    }
    let simplified = simplify(args);
    let args = simplified.as_deref().unwrap_or(args);
    let (main, alpha) = match args.iter().position(|t| matches!(t, Tok::Delim('/'))) {
        Some(slash) => (&args[..slash], comp(args[slash + 1..].iter().find(|t| !matches!(t, Tok::Ws))?, 1.0)?),
        None => (args, 1.0),
    };
    let v: Vec<&Tok> = main.iter().filter(|t| !matches!(t, Tok::Ws | Tok::Comma)).collect();
    let alpha = alpha.clamp(0.0, 1.0);
    match (name, v.len()) {
        ("oklch", 3) => {
            let (l, c, h) = (comp(v[0], 1.0)?.clamp(0.0, 1.0), comp(v[1], 0.4)?.max(0.0), hue(v[2])?.to_radians());
            Some(oklab_to_color(l, c * h.cos(), c * h.sin(), alpha))
        }
        ("oklab", 3) => Some(oklab_to_color(comp(v[0], 1.0)?.clamp(0.0, 1.0), comp(v[1], 0.4)?, comp(v[2], 0.4)?, alpha)),
        ("lab", 3) => Some(lab_to_color(comp(v[0], 100.0)?.clamp(0.0, 100.0), comp(v[1], 125.0)?, comp(v[2], 125.0)?, alpha)),
        ("lch", 3) => {
            let (l, c, h) = (comp(v[0], 100.0)?.clamp(0.0, 100.0), comp(v[1], 150.0)?.max(0.0), hue(v[2])?.to_radians());
            Some(lab_to_color(l, c * h.cos(), c * h.sin(), alpha))
        }
        ("hwb", 3) => {
            let (h, w, b) = (hue(v[0])?.rem_euclid(360.0) / 60.0, comp(v[1], 1.0)?.clamp(0.0, 1.0), comp(v[2], 1.0)?.clamp(0.0, 1.0));
            let (w, b) = if w + b > 1.0 { (w / (w + b), b / (w + b)) } else { (w, b) };
            let f = |n: f32| {
                let k = (n + h).rem_euclid(6.0);
                let pure = 1.0 - (k.min(4.0 - k).clamp(0.0, 1.0));
                pure * (1.0 - w - b) + w
            };
            Some(Color { r: to8(f(5.0)), g: to8(f(3.0)), b: to8(f(1.0)), a: to8(alpha) })
        }
        ("color", 4) => {
            let Tok::Ident(space) = v[0] else { return None };
            let (r, g, b) = (comp(v[1], 1.0)?, comp(v[2], 1.0)?, comp(v[3], 1.0)?);
            match space.to_ascii_lowercase().as_str() {
                "srgb" | "display-p3" | "a98-rgb" | "rec2020" => Some(Color { r: to8(r), g: to8(g), b: to8(b), a: to8(alpha) }),
                "srgb-linear" => Some(Color { r: to8(gamma(r)), g: to8(gamma(g)), b: to8(gamma(b)), a: to8(alpha) }),
                _ => None,
            }
        }
        _ => None,
    }
}

fn color_mix(args: &[Tok]) -> Option<Color> {
    let parts: Vec<&[Tok]> = args.split(|t| matches!(t, Tok::Comma)).collect();
    if parts.len() != 3 {
        return None;
    }
    let space: Vec<String> = parts[0]
        .iter()
        .filter_map(|t| match t {
            Tok::Ident(s) => Some(s.to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    if space.first().map(String::as_str) != Some("in") {
        return None;
    }
    let perceptual = matches!(space.get(1).map(String::as_str), Some("oklab" | "oklch" | "lab" | "lch"));
    let side = |toks: &[Tok]| -> Option<(Color, Option<f32>)> {
        let simplified = simplify(toks);
        let toks = simplified.as_deref().unwrap_or(toks);
        let mut color = None;
        let mut pct = None;
        for t in toks.iter().filter(|t| !matches!(t, Tok::Ws)) {
            match t {
                Tok::Pct(p) => pct = Some(p.clamp(0.0, 100.0)),
                // currentcolor is not known here: mix as if the text were black.
                other => color = Some(parse_color(other)?.unwrap_or(Color::BLACK)),
            }
        }
        Some((color?, pct))
    };
    let (c1, p1) = side(parts[1])?;
    let (c2, p2) = side(parts[2])?;
    let (p1, p2) = match (p1, p2) {
        (None, None) => (50.0, 50.0),
        (Some(a), None) => (a, 100.0 - a),
        (None, Some(b)) => (100.0 - b, b),
        (Some(a), Some(b)) => (a, b),
    };
    let total = p1 + p2;
    if total <= 0.0 {
        return None;
    }
    let (w1, w2) = (p1 / total, p2 / total);
    let (a1, a2) = (c1.a as f32 / 255.0, c2.a as f32 / 255.0);
    let alpha = a1 * w1 + a2 * w2;
    if alpha <= 0.0 {
        return Some(Color::TRANSPARENT);
    }
    // Colours are mixed premultiplied, so a transparent side only fades the other.
    let mix = |x1: f32, x2: f32| (x1 * a1 * w1 + x2 * a2 * w2) / alpha;
    let out_alpha = alpha * (total.min(100.0) / 100.0);
    if perceptual {
        let (l1, l2) = (color_to_oklab(c1), color_to_oklab(c2));
        Some(oklab_to_color(mix(l1[0], l2[0]), mix(l1[1], l2[1]), mix(l1[2], l2[2]), out_alpha))
    } else {
        let ch = |x1: u8, x2: u8| mix(x1 as f32, x2 as f32).round().clamp(0.0, 255.0) as u8;
        Some(Color { r: ch(c1.r, c2.r), g: ch(c1.g, c2.g), b: ch(c1.b, c2.b), a: to8(out_alpha) })
    }
}

// ───────────────────────────── @supports ─────────────────────────────

fn supports_test(t: &Tok) -> Option<bool> {
    match t {
        Tok::Paren(inner) => {
            let body = trim(inner);
            // "(property: value)" is supported when the declaration parses; anything else is a nested condition.
            if let (Some(Tok::Ident(name)), Some(colon)) = (body.first(), body.iter().position(|t| matches!(t, Tok::Colon))) {
                if body[1..colon].iter().all(|t| matches!(t, Tok::Ws)) {
                    if name.starts_with("--") {
                        return Some(true);
                    }
                    let value = &body[colon + 1..];
                    let simplified = simplify(value);
                    return Some(parse_declaration(&name.to_ascii_lowercase(), simplified.as_deref().unwrap_or(value), &mut Vec::new()));
                }
            }
            Some(supports(body))
        }
        Tok::Function(name, args) if name == "selector" => Some(crate::css::parse_selector_list(args).is_some()),
        Tok::Function(..) => Some(false),
        _ => None,
    }
}

/// Evaluate an `@supports` condition.
pub fn supports(prelude: &[Tok]) -> bool {
    let v: Vec<&Tok> = prelude.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
    let mut i = 0;
    let term = |i: &mut usize| -> Option<bool> {
        let negate = matches!(v.get(*i), Some(Tok::Ident(s)) if s.eq_ignore_ascii_case("not"));
        if negate {
            *i += 1;
        }
        let r = supports_test(v.get(*i)?)?;
        *i += 1;
        Some(r != negate)
    };
    let Some(mut result) = term(&mut i) else { return false };
    while i < v.len() {
        let Tok::Ident(op) = v[i] else { return false };
        i += 1;
        let Some(rhs) = term(&mut i) else { return false };
        match op.to_ascii_lowercase().as_str() {
            "and" => result &= rhs,
            "or" => result |= rhs,
            _ => return false,
        }
    }
    result
}
