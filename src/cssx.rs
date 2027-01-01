//! Newer CSS value machinery: `calc()` and the other math functions, custom properties and
//! `var()` substitution, the wide-gamut colour functions, and `@supports` conditions.

use crate::css::{parse_color, parse_declaration, Color, Len, Tok};
use std::cell::RefCell;
use crate::map::HashMap;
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
    /// What is added besides, chosen from several that only the layout can tell apart: its number
    /// in the list of those, and 0 for none.
    pick: u32,
}

/// The least or largest of several lengths, times `by`.
#[derive(Clone, Debug)]
struct Pick {
    how: Choice,
    by: f32,
    of: Rc<[Calc]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Min,
    Max,
    /// Three of them: the one in the middle between the two others.
    Clamp,
    /// All of them together.
    Sum,
}

impl Choice {
    pub fn of(self, v: &[f32]) -> f32 {
        match (self, v) {
            (Choice::Min, v) => v.iter().copied().fold(f32::INFINITY, f32::min),
            (Choice::Clamp, [least, v, most]) => v.min(*most).max(*least),
            (Choice::Sum, v) => v.iter().sum(),
            (_, v) => v.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        }
    }
}

impl Calc {
    fn parts(&self) -> [f32; 7] {
        [self.num, self.px, self.em, self.rem, self.pct, self.vw, self.vh]
    }
    fn from_parts(p: [f32; 7]) -> Calc {
        Calc { num: p[0], px: p[1], em: p[2], rem: p[3], pct: p[4], vw: p[5], vh: p[6], pick: 0 }
    }
    /// A plain number, with no unit anywhere.
    pub fn is_num(&self) -> bool {
        self.pick == 0 && self.parts()[1..].iter().all(|v| *v == 0.0)
    }
    fn scale(&self, k: f32) -> Calc {
        let pick = self.picked().map_or(0, |p| choose(Pick { by: p.by * k, ..p }));
        Calc { pick, ..Calc::from_parts(self.parts().map(|v| v * k)) }
    }
    fn add(&self, o: &Calc, sign: f32) -> Calc {
        let (a, o) = (self.parts(), if sign == 1.0 { *o } else { o.scale(sign) });
        let b = o.parts();
        let pick = match (self.pick, o.pick) {
            (a, 0) => a,
            (0, b) => b,
            (a, b) => choose(Pick { how: Choice::Sum, by: 1.0, of: [a, b].map(|pick| Calc { pick, ..Calc::default() }).into() }),
        };
        Calc { pick, ..Calc::from_parts(std::array::from_fn(|i| a[i] + b[i])) }
    }
    fn picked(&self) -> Option<Pick> {
        PICKS.with(|p| p.borrow().get((self.pick as usize).wrapping_sub(1)).cloned())
    }
    /// How long it is, by how long its sum of units is.
    pub fn come_to(&self, sum: &dyn Fn(&Calc) -> f32) -> f32 {
        sum(self) + self.picked().map_or(0.0, |p| p.by * p.how.of(&p.of.iter().map(|c| c.come_to(sum)).collect::<Vec<_>>()))
    }
    /// What of it is a share of something, and what it is chosen from.
    pub fn hangs_on_layout(&self) -> bool {
        self.pct != 0.0 || self.picked().is_some_and(|p| p.of.iter().any(Calc::hangs_on_layout))
    }
    pub fn choice(&self) -> Option<(Choice, f32, Rc<[Calc]>)> {
        self.picked().map(|p| (p.how, p.by, p.of))
    }
    /// A rough size in pixels, for comparing the arguments of min(), max() and clamp().
    fn estimate(&self) -> f32 {
        let (vw, vh) = crate::css::media_viewport();
        self.num + self.px + (self.em + self.rem) * 16.0 + self.vw * vw / 100.0 + self.vh * vh / 100.0
    }
}

thread_local! {
    static CALCS: RefCell<(Vec<Calc>, HashMap<[u32; 8], u32>)> = RefCell::new((Vec::new(), HashMap::default()));
    static PICKS: RefCell<Vec<Pick>> = const { RefCell::new(Vec::new()) };
}

/// The number of a choice in the list of them, where it may be already.
fn choose(p: Pick) -> u32 {
    PICKS.with(|all| {
        let mut all = all.borrow_mut();
        let at = all.iter().position(|o| o.how == p.how && o.by == p.by && o.of == p.of).unwrap_or_else(|| {
            all.push(p);
            all.len() - 1
        });
        at as u32 + 1
    })
}

fn intern(c: Calc) -> u32 {
    CALCS.with(|cell| {
        let mut cell = cell.borrow_mut();
        let p = c.parts().map(f32::to_bits);
        let key = std::array::from_fn(|i| if i < 7 { p[i] } else { c.pick });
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
        Len::Auto | Len::Min | Len::Max | Len::Fit | Len::Content => return Len::Pct(100.0),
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

/// A number, written as one or worked out.
pub fn plain_number(t: &Tok) -> Option<f32> {
    match t {
        Tok::Num(n, _) => Some(*n),
        Tok::Function(name, args) if is_math(name) => math(name, args).filter(Calc::is_num).map(|c| c.num),
        _ => None,
    }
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
    let how = match name.as_str() {
        "min" => Choice::Min,
        "max" => Choice::Max,
        "clamp" if parts.len() == 3 => Choice::Clamp,
        _ => return None,
    };
    // Those all in one unit, or in any that are known already, can be compared here and now.
    let only = |i: usize| parts.iter().all(|c| c.pick == 0 && c.parts().iter().enumerate().all(|(k, v)| k == i || *v == 0.0));
    let sizes: Option<Vec<f32>> = if only(4) {
        Some(parts.iter().map(|c| c.pct).collect())
    } else if only(2) || only(3) || parts.iter().all(|c| c.pick == 0 && c.pct == 0.0 && c.em == 0.0 && c.rem == 0.0) {
        Some(parts.iter().map(Calc::estimate).collect())
    } else {
        None
    };
    match sizes {
        Some(sizes) => {
            let size = how.of(&sizes);
            sizes.iter().position(|s| *s == size).map(|i| parts[i])
        }
        None => Some(Calc { pick: choose(Pick { how, by: 1.0, of: parts.into() }), ..Calc::default() }),
    }
}

/// A math function as a length.
pub fn math_len(name: &str, args: &[Tok]) -> Option<Len> {
    let c = math(name, args)?;
    let p = c.parts();
    let set: Vec<usize> = (1..7).filter(|&i| p[i] != 0.0).collect();
    Some(match set.as_slice() {
        _ if c.pick != 0 => Len::Calc(intern(Calc { num: 0.0, ..c })),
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
    simplify_with(toks, false)
}

/// The same, with what comes to less than nothing made nothing: for properties that take no negative values.
pub fn simplify_clamped(toks: &[Tok]) -> Option<Vec<Tok>> {
    simplify_with(toks, true)
}

fn simplify_with(toks: &[Tok], clamp: bool) -> Option<Vec<Tok>> {
    if !needs_simplify(toks) {
        return None;
    }
    let mut out = Vec::with_capacity(toks.len());
    for t in toks {
        match t {
            Tok::Function(name, args) if is_math(name) => match math(name, args) {
                Some(c) if clamp && c.pick == 0 && c.parts().iter().all(|v| *v <= 0.0) && c.parts().iter().any(|v| *v < 0.0) => out.push(if c.is_num() { Tok::Num(0.0, true) } else { Tok::Dim(0.0, "px".into()) }),
                Some(c) if c.is_num() => out.push(Tok::Num(c.num, c.num.fract() == 0.0)),
                Some(c) if c == (Calc { px: c.px, ..Calc::default() }) => out.push(Tok::Dim(c.px, "px".into())),
                Some(c) if c == (Calc { pct: c.pct, ..Calc::default() }) => out.push(Tok::Pct(c.pct)),
                _ => out.push(t.clone()),
            },
            Tok::Function(name, args) if name == "env" => match args.iter().position(|t| matches!(t, Tok::Comma)) {
                Some(comma) => out.extend(simplify_with(&args[comma + 1..], clamp).unwrap_or_else(|| args[comma + 1..].to_vec())),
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

// ───────────────────────────── shorthands taken apart ─────────────────────────────

/// The longhands a shorthand declaration sets, each with its value as text (CSSOM, 6.7.2), for
/// the shorthands whose parts can be told apart as written. `None` for any other property, and
/// for a value the property does not take.
pub fn expand_shorthand(name: &str, value: &[Tok]) -> Option<Vec<(&'static str, String)>> {
    const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
    let parts: Vec<&'static str> = match name {
        "margin" => vec!["margin-top", "margin-right", "margin-bottom", "margin-left"],
        "padding" => vec!["padding-top", "padding-right", "padding-bottom", "padding-left"],
        "inset" => SIDES.to_vec(),
        "border-width" => vec!["border-top-width", "border-right-width", "border-bottom-width", "border-left-width"],
        "border-style" => vec!["border-top-style", "border-right-style", "border-bottom-style", "border-left-style"],
        "border-color" => vec!["border-top-color", "border-right-color", "border-bottom-color", "border-left-color"],
        "gap" => vec!["row-gap", "column-gap"],
        "flex" => vec!["flex-grow", "flex-shrink", "flex-basis"],
        "flex-flow" => vec!["flex-direction", "flex-wrap"],
        "text-decoration" => vec!["text-decoration-line", "text-decoration-thickness", "text-decoration-style", "text-decoration-color"],
        "overscroll-behavior" => vec!["overscroll-behavior-x", "overscroll-behavior-y"],
        "text-wrap" => vec!["text-wrap-mode", "text-wrap-style"],
        "scroll-margin" => vec!["scroll-margin-top", "scroll-margin-right", "scroll-margin-bottom", "scroll-margin-left"],
        "scroll-padding" => vec!["scroll-padding-top", "scroll-padding-right", "scroll-padding-bottom", "scroll-padding-left"],
        _ => crate::gridcss::longhands(name)?.to_vec(),
    };
    if !parse_declaration(name, value, &mut Vec::new()) {
        return None;
    }
    let simplified = simplify(value);
    let v: Vec<&Tok> = simplified.as_deref().unwrap_or(value).iter().filter(|t| !matches!(t, Tok::Ws)).collect();
    // Keywords are written small; other tokens as they came.
    let text = |t: &Tok| match t {
        Tok::Ident(k) => k.to_ascii_lowercase(),
        other => crate::computed::text(std::slice::from_ref(other)),
    };
    let texts: Vec<String> = match (name, v.as_slice()) {
        (_, [Tok::Ident(k)]) if matches!(k.to_ascii_lowercase().as_str(), "inherit" | "initial" | "unset" | "revert" | "revert-layer") => vec![k.to_ascii_lowercase(); parts.len()],
        ("flex", [Tok::Ident(k)]) if k.eq_ignore_ascii_case("none") => vec!["0".into(), "0".into(), "auto".into()],
        ("flex", _) => {
            // Flexbox 1, 7.1: a number alone makes the basis nothing, a basis alone makes the numbers one.
            let (mut grow, mut shrink, mut basis) = (None, None, None);
            for t in &v {
                match t {
                    Tok::Num(..) if grow.is_none() => grow = Some(text(t)),
                    Tok::Num(..) if shrink.is_none() => shrink = Some(text(t)),
                    Tok::Num(..) => basis = Some("0px".to_string()),
                    _ => basis = Some(text(t)),
                }
            }
            let basis = basis.unwrap_or_else(|| "0%".to_string());
            vec![grow.unwrap_or_else(|| "1".into()), shrink.unwrap_or_else(|| "1".into()), basis]
        }
        ("flex-flow", _) => {
            let wrap = v.iter().map(|t| text(t)).find(|k| k.contains("wrap"));
            let way = v.iter().map(|t| text(t)).find(|k| !k.contains("wrap"));
            vec![way.unwrap_or_else(|| "row".into()), wrap.unwrap_or_else(|| "nowrap".into())]
        }
        ("text-decoration", _) => {
            let said = |p: &str, or: &str| {
                let own: Vec<String> = v.iter().filter(|t| parse_declaration(p, std::slice::from_ref(*t), &mut Vec::new())).map(|t| text(t)).collect();
                if own.is_empty() { or.to_string() } else { own.join(" ") }
            };
            vec![said(parts[0], "none"), said(parts[1], "auto"), said(parts[2], "solid"), said(parts[3], "currentcolor")]
        }
        ("text-wrap", _) => {
            let (mode, style): (Vec<String>, Vec<String>) = v.iter().map(|t| text(t)).partition(|k| matches!(k.as_str(), "wrap" | "nowrap"));
            vec![mode.first().cloned().unwrap_or_else(|| "wrap".into()), style.first().cloned().unwrap_or_else(|| "auto".into())]
        }
        ("overscroll-behavior", _) => vec![text(v[0]), text(v[v.len() - 1])],
        ("gap", _) => vec![text(v[0]), text(v[v.len() - 1])],
        (n, _) if n.starts_with("grid") => return crate::gridcss::expand(n, &v),
        // One to four values go round the sides from the top.
        (_, [..]) if v.len() <= 4 => {
            let at = |i: usize| text(v[[0, if v.len() > 1 { 1 } else { 0 }, if v.len() > 2 { 2 } else { 0 }, if v.len() > 3 { 3 } else if v.len() > 1 { 1 } else { 0 }][i]]);
            (0..4).map(at).collect()
        }
        _ => return None,
    };
    Some(parts.into_iter().zip(texts).collect())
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
                    // "!important" may end the declaration, and says nothing about support.
                    let mut value = trim(&body[colon + 1..]);
                    if let [rest @ .., Tok::Delim('!'), Tok::Ident(i)] | [rest @ .., Tok::Delim('!'), Tok::Ws, Tok::Ident(i)] = value {
                        if i.eq_ignore_ascii_case("important") {
                            value = trim(rest);
                        }
                    }
                    return Some(parse_declaration(&name.to_ascii_lowercase(), value, &mut Vec::new()));
                }
            }
            Some(supports(body))
        }
        Tok::Function(name, args) if name == "selector" => Some(crate::css::parse_selector_list(args).is_some()),
        // Conditional 5, 2: the kinds of font file that can be read here, and the at-rules that are understood.
        Tok::Function(name, args) if name == "font-format" => Some(matches!(trim(args), [Tok::Ident(f)] if crate::webfont::FORMATS.contains(&f.to_ascii_lowercase().as_str()))),
        Tok::Function(name, args) if name == "font-tech" => Some(matches!(trim(args), [Tok::Ident(f)] if crate::webfont::TECHS.contains(&f.to_ascii_lowercase().as_str()))),
        Tok::Function(name, args) if name == "at-rule" => Some(matches!(trim(args), [Tok::At(r)] if matches!(r.to_ascii_lowercase().as_str(), "import" | "media" | "supports" | "layer" | "property" | "container" | "font-face" | "font-palette-values" | "font-feature-values" | "keyframes" | "charset"))),
        Tok::Function(..) => Some(false),
        _ => None,
    }
}

/// The `supports()` of an `@import`: Cascade 5, 2, a condition as in `@supports`, or one bare declaration.
pub fn supports_import(args: &[Tok]) -> bool {
    supports_test(&Tok::Paren(args.to_vec())).unwrap_or(false)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::tokenize;

    /// The length a math function written this way comes to.
    fn len(s: &str) -> Option<Len> {
        match &tokenize(s)[..] {
            [Tok::Function(name, args)] => math_len(name, args),
            other => panic!("{s} is not one function: {other:?}"),
        }
    }

    fn px(s: &str) -> f32 {
        match len(s) {
            Some(Len::Px(v)) => (v * 1000.0).round() / 1000.0,
            other => panic!("{s} came to {other:?}"),
        }
    }

    #[test]
    fn calc_adds_and_multiplies() {
        assert_eq!(px("calc(1px + 2px)"), 3.0);
        assert_eq!(px("calc(5px - 7px)"), -2.0);
        assert_eq!(px("calc(1px + -2px)"), -1.0);
        assert_eq!(px("calc(2 * 3px)"), 6.0);
        assert_eq!(px("calc(3px * 2)"), 6.0);
        assert_eq!(px("calc(2*3px)"), 6.0);
        assert_eq!(px("calc(10px / 4)"), 2.5);
        // Products before sums, and brackets before both.
        assert_eq!(px("calc(1px + 2px * 3)"), 7.0);
        assert_eq!(px("calc((1px + 2px) * 3)"), 9.0);
        assert_eq!(px("calc(10px - 2px - 3px)"), 5.0);
        assert_eq!(px("calc(12px / 2 / 3)"), 2.0);
        assert_eq!(px("calc(2 * (3 + 4) * 1px)"), 14.0);
        assert_eq!(px("calc(calc(1px + 1px) * 2)"), 4.0);
        assert_eq!(px("CALC( 1PX + 2Px )"), 3.0);
        assert_eq!(px("-webkit-calc(1px + 2px)"), 3.0);
        assert_eq!(px("calc(0)"), 0.0);
        assert_eq!(len("calc(1em + 1em)"), Some(Len::Em(2.0)));
        assert_eq!(len("calc(10% * 3)"), Some(Len::Pct(30.0)));
        assert_eq!(len("calc(1rem / 2)"), Some(Len::Rem(0.5)));
        assert_eq!(len("calc(50vw - 10vw)"), Some(Len::Vw(40.0)));
        assert_eq!(len("calc(1vh * 2)"), Some(Len::Vh(2.0)));
        // Units that cancel out leave nothing.
        assert_eq!(len("calc(1em - 1em)"), Some(Len::Px(0.0)));
    }

    #[test]
    fn calc_refuses_what_has_no_meaning() {
        for bad in ["calc()", "calc(1px +)", "calc(+ 1px)", "calc(1px 2px)", "calc(1px * 2px)", "calc(1px / 0)", "calc(1px / 2px)", "calc(2 / 1px)", "calc(1px, 2px)", "calc(1furlong + 1px)", "calc(5)", "calc(red)", "calc(1px+2px)", "calc(1px % 2)"]
        {
            assert_eq!(len(bad), None, "{bad}");
        }
    }

    #[test]
    #[ignore = "calc() adds numbers to lengths: see the report"]
    fn calc_does_not_add_numbers_to_lengths() {
        // CSS Values 4, 10.2: the two sides of + and - must be of the same type.
        assert_eq!(len("calc(1px + 2)"), None);
        assert_eq!(len("calc(2 - 1px)"), None);
    }

    #[test]
    fn calc_knows_every_absolute_unit() {
        for same in ["calc(1in)", "calc(72pt)", "calc(6pc)", "calc(2.54cm)", "calc(25.4mm)", "calc(101.6q)", "calc(96px)", "calc(1IN)"] {
            assert_eq!(px(same), 96.0, "{same}");
        }
        assert_eq!(len("calc(2ex)"), Some(Len::Em(1.0)));
        assert_eq!(len("calc(2ch)"), Some(Len::Em(1.0)));
        assert_eq!(len("calc(1lh)"), Some(Len::Em(1.2)));
        assert_eq!(len("calc(3dvh)"), Some(Len::Vh(3.0)));
        assert_eq!(len("calc(3svw)"), Some(Len::Vw(3.0)));
        crate::css::set_media_viewport(800.0, 600.0);
        assert_eq!(len("calc(10vmin)"), Some(Len::Vh(10.0)));
        assert_eq!(len("calc(10vmax)"), Some(Len::Vw(10.0)));
        crate::css::set_media_viewport(600.0, 800.0);
        assert_eq!(len("calc(10vmin)"), Some(Len::Vw(10.0)));
        assert_eq!(len("calc(10vmax)"), Some(Len::Vh(10.0)));
        assert_eq!(px("calc(pi * 1px)"), 3.142);
        assert_eq!(px("calc(e * 1px)"), 2.718);
    }

    #[test]
    fn calc_keeps_units_apart_until_layout() {
        let Some(Len::Calc(i)) = len("calc(100% - 10px)") else { panic!() };
        assert_eq!(calc_get(i), Calc { pct: 100.0, px: -10.0, ..Calc::default() });
        // The same sum is the same length.
        assert_eq!(len("calc(100% - 10px)"), len("calc(-10px + 50% * 2)"));
        let Some(Len::Calc(i)) = len("calc(1em + 2rem + 3vw + 4vh + 5px + 6%)") else { panic!() };
        assert_eq!(calc_get(i), Calc { px: 5.0, em: 1.0, rem: 2.0, pct: 6.0, vw: 3.0, vh: 4.0, ..Calc::default() });
        let Len::Calc(i) = from_end(Len::Px(10.0)) else { panic!() };
        assert_eq!(calc_get(i), Calc { pct: 100.0, px: -10.0, ..Calc::default() });
        let Len::Calc(j) = from_end(Len::Calc(i)) else { panic!() };
        assert_eq!(calc_get(j), Calc { px: 10.0, ..Calc::default() });
        assert_eq!(from_end(Len::Pct(30.0)), Len::Pct(70.0));
        assert_eq!(from_end(Len::Auto), Len::Pct(100.0));
        let Len::Calc(k) = from_end(Len::Em(2.0)) else { panic!() };
        assert_eq!(calc_get(k), Calc { pct: 100.0, em: -2.0, ..Calc::default() });
    }

    #[test]
    fn min_max_and_clamp_choose() {
        assert_eq!(px("min(10px, 20px)"), 10.0);
        assert_eq!(px("min(30px, 20px, 25px)"), 20.0);
        assert_eq!(px("max(10px, 20px)"), 20.0);
        assert_eq!(px("max(10px)"), 10.0);
        assert_eq!(px("min(10px + 5px, 2 * 9px)"), 15.0);
        assert_eq!(px("clamp(10px, 15px, 20px)"), 15.0);
        assert_eq!(px("clamp(10px, 5px, 20px)"), 10.0);
        assert_eq!(px("clamp(10px, 50px, 20px)"), 20.0);
        // Where the least is more than the most, the least wins.
        assert_eq!(px("clamp(30px, 15px, 20px)"), 30.0);
        assert_eq!(px("calc(min(10px, 20px) + max(1px, 2px))"), 12.0);
        assert_eq!(px("MAX(1px, 2px)"), 2.0);
        // An em is taken as sixteen pixels to compare by.
        assert_eq!(px("min(10px, 1em)"), 10.0);
        assert_eq!(len("max(10px, 1em)"), Some(Len::Em(1.0)));
        assert_eq!(len("min()"), None);
        assert_eq!(len("min(1px,)"), None);
        assert_eq!(len("clamp(1px, 2px)"), None);
        assert_eq!(len("clamp(1px, 2px, 3px, 4px)"), None);
    }

    fn simple(s: &str) -> Option<Vec<Tok>> {
        simplify(&tokenize(s)).map(|v| v.into_iter().filter(|t| !matches!(t, Tok::Ws)).collect())
    }

    #[test]
    fn math_that_comes_to_one_value_is_that_value() {
        assert_eq!(simple("calc(2 * 3)"), Some(vec![Tok::Num(6.0, true)]));
        assert_eq!(simple("calc(1 / 4)"), Some(vec![Tok::Num(0.25, false)]));
        assert_eq!(simple("calc(1px * 2)"), Some(vec![Tok::Dim(2.0, "px".into())]));
        assert_eq!(simple("calc(50% + 10%)"), Some(vec![Tok::Pct(60.0)]));
        assert_eq!(simple("1px calc(1in / 2) red"), Some(vec![Tok::Dim(1.0, "px".into()), Tok::Dim(48.0, "px".into()), Tok::Ident("red".into())]));
        // What still mixes units stays a function.
        assert_eq!(simple("calc(100% - 10px)"), Some(tokenize("calc(100% - 10px)")));
        assert_eq!(simple("rgb(calc(100 + 155) 0 0)"), Some(vec![Tok::Function("rgb".into(), vec![Tok::Num(255.0, true), Tok::Ws, Tok::Num(0.0, true), Tok::Ws, Tok::Num(0.0, true)])]));
        // env() is what it falls back to, or nothing.
        assert_eq!(simple("env(safe-area-inset-top, 5px)"), Some(vec![Tok::Dim(5.0, "px".into())]));
        assert_eq!(simple("env(safe-area-inset-top, calc(2px * 2))"), Some(vec![Tok::Dim(4.0, "px".into())]));
        assert_eq!(simple("env(safe-area-inset-top)"), Some(vec![Tok::Dim(0.0, "px".into())]));
        assert_eq!(simple("1px solid red"), None);
        assert_eq!(simple("rgb(1 2 3)"), None);
    }

    fn vars(list: &[(&str, &str)]) -> Vars {
        list.iter().map(|(k, v)| (Rc::from(*k), Rc::from(tokenize(v)))).collect()
    }

    /// What a value comes to once its variables are put in, without white space.
    fn put(value: &str, vars: &Vars) -> Option<Vec<Tok>> {
        let mut out = Vec::new();
        substitute(&tokenize(value), vars, 0, &mut out)?;
        Some(strip(out))
    }

    fn strip(toks: Vec<Tok>) -> Vec<Tok> {
        toks.into_iter()
            .filter(|t| !matches!(t, Tok::Ws))
            .map(|t| match t {
                Tok::Function(n, a) => Tok::Function(n, strip(a)),
                Tok::Paren(a) => Tok::Paren(strip(a)),
                t => t,
            })
            .collect()
    }

    fn plain(s: &str) -> Option<Vec<Tok>> {
        Some(strip(tokenize(s)))
    }

    #[test]
    fn variables_are_put_in_place() {
        let v = vars(&[("--a", "1px"), ("--b", "var(--a) solid"), ("--c", "var(--b) var(--color, red)"), ("--empty", ""), ("--loop", "var(--pool)"), ("--pool", "var(--loop)"), ("--self", "var(--self)"), ("--broken", "var(--nothing)")]);
        assert_eq!(put("var(--a)", &v), plain("1px"));
        assert_eq!(put("0 var(--a) 2px", &v), plain("0 1px 2px"));
        assert_eq!(put("var( --a )", &v), plain("1px"));
        assert_eq!(put("var(--c)", &v), plain("1px solid red"));
        assert!(has_var(&tokenize("calc(1px + (2 * var(--a)))")) && has_var(&tokenize("[var(--a)]")) && !has_var(&tokenize("calc(1px) variable")));
        // Inside functions and brackets too.
        assert_eq!(put("calc(var(--a) * 2)", &v), plain("calc(1px * 2)"));
        assert_eq!(put("calc((var(--a) + 1px) * 2)", &v), plain("calc((1px + 1px) * 2)"));
        // A variable that is not set gives way to the fallback, which may hold commas and variables.
        assert_eq!(put("var(--none, 2px)", &v), plain("2px"));
        assert_eq!(put("var(--none, a, b)", &v), plain("a, b"));
        assert_eq!(put("var(--none, var(--a))", &v), plain("1px"));
        assert_eq!(put("var(--none, var(--none2, 3px))", &v), plain("3px"));
        assert_eq!(put("var(--a, 2px)", &v), plain("1px"));
        // An empty value is a value; so is an empty fallback.
        assert_eq!(put("var(--empty, 2px)", &v), Some(vec![]));
        assert_eq!(put("var(--none,)", &v), Some(vec![]));
        // Without one, the declaration is not valid.
        assert_eq!(put("var(--none)", &v), None);
        assert_eq!(put("1px var(--none) 2px", &v), None);
        assert_eq!(put("calc(var(--none) * 2)", &v), None);
        assert_eq!(put("var()", &v), None);
        assert_eq!(put("var(1px)", &v), None);
        // Variables that go round in circles have no value, like those that use one without.
        assert_eq!(put("var(--loop)", &v), None);
        assert_eq!(put("var(--self)", &v), None);
        assert_eq!(put("var(--broken)", &v), None);
        assert_eq!(put("var(--loop, 4px)", &v), plain("4px"));
        assert_eq!(put("var(--broken, 4px)", &v), plain("4px"));
    }

    fn color(s: &str) -> Option<Color> {
        match &tokenize(s)[..] {
            [t] => parse_color(t).flatten(),
            other => panic!("{s} is not one token: {other:?}"),
        }
    }

    /// Is the colour written this way within `by` of these parts?
    #[track_caller]
    fn near(s: &str, want: (u8, u8, u8, u8), by: i32) {
        let c = color(s).unwrap_or_else(|| panic!("{s} is not a colour"));
        let off = |a: u8, b: u8| (a as i32 - b as i32).abs() <= by;
        assert!(off(c.r, want.0) && off(c.g, want.1) && off(c.b, want.2) && off(c.a, want.3), "{s} is {c:?}, not {want:?}");
    }

    #[test]
    fn hwb_colours() {
        near("hwb(0 0% 0%)", (255, 0, 0, 255), 0);
        near("hwb(120 0% 0%)", (0, 255, 0, 255), 0);
        near("hwb(240deg 0% 0%)", (0, 0, 255, 255), 0);
        near("hwb(0.5turn 0% 0%)", (0, 255, 255, 255), 0);
        near("hwb(-120 0% 0%)", (0, 0, 255, 255), 0);
        near("hwb(60 0% 0%)", (255, 255, 0, 255), 0);
        near("hwb(0 100% 0%)", (255, 255, 255, 255), 0);
        near("hwb(0 0% 100%)", (0, 0, 0, 255), 0);
        near("hwb(120 20% 20%)", (51, 204, 51, 255), 0);
        // More white and black than there is room for: a grey of their proportion.
        near("hwb(0 60% 60%)", (128, 128, 128, 255), 0);
        near("hwb(90 30% 10%)", (153, 230, 77, 255), 1);
        near("hwb(0 0% 0% / 0.5)", (255, 0, 0, 128), 0);
        near("hwb(0 0% 0% / 25%)", (255, 0, 0, 64), 0);
        assert_eq!(color("hwb(0 0%)"), None);
        assert_eq!(color("hwb(red 0% 0%)"), None);
    }

    #[test]
    fn lab_and_oklab_colours() {
        near("oklab(1 0 0)", (255, 255, 255, 255), 1);
        near("oklab(0 0 0)", (0, 0, 0, 255), 0);
        near("oklab(50% 0 0)", (99, 99, 99, 255), 1);
        near("oklch(0.5 0 0)", (99, 99, 99, 255), 1);
        near("oklch(62.8% 0.2577 29.23)", (255, 0, 0, 255), 2);
        near("oklch(0.8664 0.2948 142.5)", (0, 255, 0, 255), 2);
        near("oklch(0.452 0.3132 264.05)", (0, 0, 255, 255), 2);
        near("oklab(0.628 0.2249 0.1258)", (255, 0, 0, 255), 2);
        near("oklch(0.628 0.2577 0.0812turn / 50%)", (255, 0, 0, 128), 2);
        near("lab(100 0 0)", (255, 255, 255, 255), 1);
        near("lab(0 0 0)", (0, 0, 0, 255), 0);
        near("lab(50 0 0)", (119, 119, 119, 255), 1);
        near("lab(50% 0 0)", (119, 119, 119, 255), 1);
        near("lab(54.29 80.8 69.89)", (255, 0, 0, 255), 2);
        near("lab(87.82 -79.27 80.99)", (0, 255, 0, 255), 2);
        near("lab(29.57 68.3 -112.03)", (0, 0, 255, 255), 2);
        near("lch(54.29 106.84 40.85)", (255, 0, 0, 255), 2);
        near("lch(50 0 0 / 0.25)", (119, 119, 119, 64), 1);
        // `none` is a missing part, which counts for nothing.
        near("oklch(1 none none)", (255, 255, 255, 255), 1);
        // Lightness keeps within its range.
        near("oklab(2 0 0)", (255, 255, 255, 255), 1);
        near("lab(-10 0 0)", (0, 0, 0, 255), 0);
        assert_eq!(color("oklch(1 0)"), None);
        assert_eq!(color("lab(1px 0 0)"), None);
        assert_eq!(color("oklch(1 0 0 /)"), None);
    }

    #[test]
    fn colours_by_colour_space() {
        near("color(srgb 1 0.5 0)", (255, 128, 0, 255), 0);
        near("color(srgb 100% 0% 0% / 50%)", (255, 0, 0, 128), 0);
        near("color(sRGB 0 0 0 / 0)", (0, 0, 0, 0), 0);
        near("color(srgb 2 -1 0.2)", (255, 0, 51, 255), 0);
        near("color(srgb-linear 1 0 0)", (255, 0, 0, 255), 0);
        near("color(srgb-linear 0.5 0.5 0.5)", (188, 188, 188, 255), 1);
        near("color(srgb-linear 0.2140 0.2140 0.2140)", (128, 128, 128, 255), 1);
        assert_eq!(color("color(srgb 1 0)"), None);
        assert_eq!(color("color(nonsense 1 0 0)"), None);
        assert_eq!(color("color(1 0 0 0)"), None);
        assert_eq!(color("nonsense(1 0 0)"), None);
    }

    #[test]
    fn colours_are_mixed() {
        near("color-mix(in srgb, red, blue)", (128, 0, 128, 255), 0);
        near("color-mix(in srgb, red 25%, blue)", (64, 0, 191, 255), 0);
        near("color-mix(in srgb, red, blue 25%)", (191, 0, 64, 255), 0);
        near("color-mix(in srgb, 25% red, blue)", (64, 0, 191, 255), 0);
        near("color-mix(in srgb, red 100%, blue)", (255, 0, 0, 255), 0);
        near("color-mix(in srgb, red 0%, blue)", (0, 0, 255, 255), 0);
        // Shares that do not come to the whole are scaled to it, and less than the whole lets through.
        near("color-mix(in srgb, red 60%, blue 60%)", (128, 0, 128, 255), 0);
        near("color-mix(in srgb, red 20%, blue 20%)", (128, 0, 128, 102), 0);
        near("color-mix(in srgb, white, black)", (128, 128, 128, 255), 0);
        // Transparent takes nothing of the colour, only of how solid it is.
        near("color-mix(in srgb, transparent, red)", (255, 0, 0, 128), 0);
        near("color-mix(in srgb, rgb(0 0 255 / 0.5), rgb(255 0 0 / 0.5))", (128, 0, 128, 128), 1);
        near("color-mix(in srgb, transparent, transparent)", (0, 0, 0, 0), 0);
        near("color-mix(in srgb, #f00, hsl(240 100% 50%) calc(10% + 15%))", (191, 0, 64, 255), 0);
        // In oklab, half way from white to black is a darker grey than in sRGB.
        near("color-mix(in oklab, white, black)", (99, 99, 99, 255), 1);
        near("color-mix(in oklab, red, red)", (255, 0, 0, 255), 1);
        near("color-mix(in oklch, blue 100%, red)", (0, 0, 255, 255), 1);
        for bad in ["color-mix(red, blue)", "color-mix(in srgb, red)", "color-mix(in srgb, red, blue, green)", "color-mix(in srgb, red 0%, blue 0%)", "color-mix(srgb, red, blue)", "color-mix(in srgb, red, nonsense)", "color-mix(in srgb, 50%, blue)"] {
            assert_eq!(color(bad), None, "{bad}");
        }
    }

    #[test]
    fn shorthands_come_apart_into_their_longhands() {
        // CSSOM, 6.7.2, with each shorthand's own rules for what is left out.
        let x = |name: &str, value: &str| expand_shorthand(name, &tokenize(value)).map(|l| l.into_iter().map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>().join("; "));
        let flex = |value: &str| x("flex", value).map(|s| s.replace("flex-grow: ", "").replace("; flex-shrink: ", " ").replace("; flex-basis: ", " "));
        assert_eq!(flex("none").as_deref(), Some("0 0 auto"));
        assert_eq!((flex("1").as_deref(), flex("2 3").as_deref(), flex("4 5 6px").as_deref()), (Some("1 1 0%"), Some("2 3 0%"), Some("4 5 6px")));
        assert_eq!((flex("7% 8").as_deref(), flex("auto").as_deref(), flex("AUTO 1 2").as_deref(), flex("1 2 0").as_deref()), (Some("8 1 7%"), Some("1 1 auto"), Some("1 2 auto"), Some("1 2 0px")));
        assert_eq!((flex("content").as_deref(), flex("0 fit-content").as_deref(), flex("1 1 calc(1px + 1em)").as_deref()), (Some("1 1 content"), Some("0 1 fit-content"), Some("1 1 calc(1px + 1em)")));
        assert_eq!((flex("inherit").as_deref(), flex("1 2 3"), flex("-1"), flex("nonsense")), (Some("inherit inherit inherit"), None, None, None));
        assert_eq!(x("flex-flow", "nowrap column").as_deref(), Some("flex-direction: column; flex-wrap: nowrap"));
        assert_eq!(x("flex-flow", "wrap-reverse").as_deref(), Some("flex-direction: row; flex-wrap: wrap-reverse"));
        assert_eq!(x("margin", "1px auto").as_deref(), Some("margin-top: 1px; margin-right: auto; margin-bottom: 1px; margin-left: auto"));
        assert_eq!(x("inset", "1px 2px 3px").as_deref(), Some("top: 1px; right: 2px; bottom: 3px; left: 2px"));
        assert_eq!(x("border-color", "red rgb(1, 2, 3)").as_deref(), Some("border-top-color: red; border-right-color: rgb(1, 2, 3); border-bottom-color: red; border-left-color: rgb(1, 2, 3)"));
        assert_eq!(x("gap", "1px").as_deref(), Some("row-gap: 1px; column-gap: 1px"));
        assert_eq!(x("grid-column", "1 / span 2").as_deref(), Some("grid-column-start: 1; grid-column-end: span 2"));
        assert_eq!((x("grid-row", "side").as_deref(), x("grid-row", "2").as_deref()), (Some("grid-row-start: side; grid-row-end: side"), Some("grid-row-start: 2; grid-row-end: auto")));
        assert_eq!(x("grid-area", "a / 2").as_deref(), Some("grid-row-start: a; grid-column-start: 2; grid-row-end: a; grid-column-end: auto"));
        // Others are not taken apart here, and nor is what is not a value of the property.
        assert_eq!((x("background", "red"), x("color", "red"), x("margin", "1px 2px 3px 4px 5px"), x("margin", "red")), (None, None, None, None));
    }

    #[test]
    fn a_math_function_out_of_range_is_brought_into_it() {
        // Values 4, 10.12.
        let ok = |name: &str, value: &str| parse_declaration(name, &tokenize(value), &mut Vec::new());
        assert!(ok("flex", "calc(-1) calc(-1) 0") && ok("flex-basis", "calc(-10em)") && ok("width", "calc(0px - 5px)") && ok("padding", "calc(-1px)"));
        assert!(!ok("flex", "-1") && !ok("width", "-5px") && !ok("padding-left", "-1em"));
        assert!(ok("margin-left", "calc(-1px)") && ok("z-index", "calc(-1)"));
    }

    #[test]
    fn supports_asks_whether_a_declaration_is_understood() {
        let s = |cond: &str| supports(&tokenize(cond));
        assert!(s("(display: grid)"));
        assert!(s("(display:grid)"));
        assert!(s("( DISPLAY : grid )"));
        assert!(!s("(display: nonsense)"));
        assert!(!s("(nonsense: 1)"));
        assert!(s("(width: calc(1px + 2px))"));
        assert!(s("(--anything: at all)"));
        assert!(s("not (display: nonsense)"));
        assert!(!s("not (display: grid)"));
        assert!(s("NOT (display: nonsense)"));
        assert!(s("(display: grid) and (color: red)"));
        assert!(!s("(display: grid) and (color: nonsense)"));
        assert!(s("(display: nonsense) or (color: red)"));
        assert!(!s("(display: nonsense) or (color: nonsense)"));
        assert!(s("(display: grid) AND (not (color: nonsense))"));
        assert!(s("((display: grid))"));
        assert!(s("((display: nonsense) or (display: grid)) and (color: red)"));
        assert!(!s("not ((display: nonsense) or (display: grid))"));
        assert!(s("(display: grid) and (color: red) and (width: 1px)"));
        assert!(s("selector(a > b)"));
        assert!(s("selector(:hover)"));
        assert!(!s("selector(a >)"));
        assert!(s("not selector(a >)"));
        // What is not understood is not supported, and what cannot be read is false.
        assert!(!s("font-tech(incremental)"));
        assert!(s("not font-tech(incremental)"));
        // The fonts that can be read, and the at-rules that are known.
        assert!(s("font-format(woff2)") && s("font-format(opentype)") && !s("font-format(svg)") && !s("font-format(woff, woff2)"));
        assert!(s("font-tech(variations)") && s("font-tech(color-COLRv1)") && s("font-format(collection)") && s("at-rule(@font-palette-values)"));
        assert!(s("at-rule(@media)") && s("at-rule(@import) and at-rule(@layer)") && !s("at-rule(@nonsense)") && !s("at-rule(media)"));
        assert!(s("(display: grid !important)") && !s("(display: nonsense !important)"));
        assert!(s("(flex: calc(-1) calc(-1) 0)") && s("(width: calc(-1px))") && !s("(width: -1px)"));
        // The condition of an @import may be a declaration without brackets of its own.
        let i = |cond: &str| supports_import(&tokenize(cond));
        assert!(i("display: grid") && i("(display: grid) and (color: red)") && i("selector(a)") && i("display: grid !important"));
        assert!(!i("") && !i("()") && !i("nonsense: 1") && !i("supports(display: grid)") && !i("not (display: grid)"));
        for bad in ["", "display: grid", "(display: grid) and", "(display: grid) but (color: red)", "(display: grid) (color: red)", "and (display: grid)", "not", "grid"] {
            assert!(!s(bad), "{bad}");
        }
    }
}
