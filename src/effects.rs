//! Transforms, filters, blending and layered backgrounds: how they are written in CSS, what they
//! compute to, and the pixel work behind them.

use crate::css::{ident, len_pct, parse_color, parse_gradient, BgRepeat, Color, Gradient, Len, Tile, Tok};
use crate::paint::Canvas;
use crate::style::Size;
use std::rc::Rc;

// ───────────────────────────── matrices ─────────────────────────────

/// x' = a·x + c·y + e, y' = b·x + d·y + f, as CSS `matrix()` orders them.
pub type Matrix = [f32; 6];
pub const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// The matrix that applies `n` first and `m` after it.
pub fn mul(m: &Matrix, n: &Matrix) -> Matrix {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

pub fn apply(m: &Matrix, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

pub fn invert(m: &Matrix) -> Option<Matrix> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-9 || !det.is_finite() {
        return None;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    Some([a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])])
}

/// The matrix moved to work around the point (x, y).
pub fn around(m: &Matrix, x: f32, y: f32) -> Matrix {
    mul(&mul(&[1.0, 0.0, 0.0, 1.0, x, y], m), &[1.0, 0.0, 0.0, 1.0, -x, -y])
}

/// The bounding box of a transformed rectangle.
pub fn map_rect(m: &Matrix, r: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let pts = [apply(m, r.0, r.1), apply(m, r.2, r.1), apply(m, r.2, r.3), apply(m, r.0, r.3)];
    let fold = |f: fn(f32, f32) -> f32, k: fn(&(f32, f32)) -> f32| pts.iter().map(k).reduce(f).unwrap();
    (fold(f32::min, |p| p.0), fold(f32::min, |p| p.1), fold(f32::max, |p| p.0), fold(f32::max, |p| p.1))
}

/// One function of a `transform` list. `L` is `Len` as written and `Size` once computed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step<L> {
    Move(L, L),
    Matrix(Matrix),
    /// Radians, clockwise.
    Rotate(f32),
    Scale(f32, f32),
    Skew(f32, f32),
}

impl Step<Size> {
    /// The step as a matrix, for a box of this size.
    pub fn matrix(&self, w: f32, h: f32) -> Matrix {
        match self {
            Step::Move(x, y) => [1.0, 0.0, 0.0, 1.0, x.or0(w), y.or0(h)],
            Step::Matrix(n) => *n,
            Step::Rotate(a) => rotation(*a),
            Step::Scale(x, y) => [*x, 0.0, 0.0, *y, 0.0, 0.0],
            Step::Skew(x, y) => [1.0, y.tan(), x.tan(), 1.0, 0.0, 0.0],
        }
    }
}

fn angle(t: &Tok) -> Option<f32> {
    match t {
        Tok::Dim(n, u) => Some(match u.as_str() {
            "deg" => n.to_radians(),
            "rad" => *n,
            "turn" => n * std::f32::consts::TAU,
            "grad" => (n * 0.9).to_radians(),
            _ => return None,
        }),
        Tok::Num(n, _) if *n == 0.0 => Some(0.0),
        _ => None,
    }
}

fn number(t: &Tok) -> Option<f32> {
    match t {
        Tok::Num(n, _) => Some(*n),
        Tok::Pct(p) => Some(p / 100.0),
        _ => None,
    }
}

fn rotation(a: f32) -> Matrix {
    let (s, c) = a.sin_cos();
    [c, s, -s, c, 0.0, 0.0]
}

/// Parse a `transform` value. Three-dimensional functions keep what shows in the plane of the page.
pub fn parse_transform(v: &[&Tok]) -> Option<Vec<Step<Len>>> {
    let zero = Len::Px(0.0);
    let mut out = Vec::new();
    for t in v {
        let Tok::Function(f, args) = t else { return None };
        let args = crate::cssx::simplify(args).unwrap_or_else(|| args.clone());
        let a: Vec<&Tok> = args.iter().filter(|t| !matches!(t, Tok::Ws | Tok::Comma)).collect();
        let nums = || a.iter().map(|t| number(t)).collect::<Option<Vec<f32>>>();
        let first = *a.first()?;
        out.push(match f.to_ascii_lowercase().as_str() {
            "translate" => Step::Move(len_pct(first)?, a.get(1).map_or(Some(zero), |t| len_pct(t))?),
            "translate3d" => Step::Move(len_pct(first)?, len_pct(a.get(1)?)?),
            "translatex" => Step::Move(len_pct(first)?, zero),
            "translatey" => Step::Move(zero, len_pct(first)?),
            "translatez" | "perspective" => Step::Move(zero, zero),
            "scale" => {
                let n = nums()?;
                Step::Scale(n[0], *n.get(1).unwrap_or(&n[0]))
            }
            "scale3d" => {
                let n = nums()?;
                Step::Scale(n[0], *n.get(1)?)
            }
            "scalex" => Step::Scale(number(first)?, 1.0),
            "scaley" => Step::Scale(1.0, number(first)?),
            "scalez" => Step::Scale(1.0, 1.0),
            "rotate" | "rotatez" => Step::Rotate(angle(first)?),
            "rotatex" => Step::Matrix([1.0, 0.0, 0.0, angle(first)?.cos(), 0.0, 0.0]),
            "rotatey" => Step::Matrix([angle(first)?.cos(), 0.0, 0.0, 1.0, 0.0, 0.0]),
            "rotate3d" => {
                let (x, y, z) = (number(first)?, number(a.get(1)?)?, number(a.get(2)?)?);
                let r = angle(a.get(3)?)?;
                let len = (x * x + y * y + z * z).sqrt().max(1e-6);
                let (x, y, z, s, c) = (x / len, y / len, z / len, r.sin(), r.cos());
                let k = 1.0 - c;
                Step::Matrix([c + x * x * k, y * x * k + z * s, x * y * k - z * s, c + y * y * k, 0.0, 0.0])
            }
            "skew" => Step::Skew(angle(first)?, a.get(1).map_or(Some(0.0), |t| angle(t))?),
            "skewx" => Step::Skew(angle(first)?, 0.0),
            "skewy" => Step::Skew(0.0, angle(first)?),
            "matrix" => Step::Matrix(nums()?.try_into().ok()?),
            "matrix3d" => {
                let n = nums().filter(|n| n.len() == 16)?;
                Step::Matrix([n[0], n[1], n[4], n[5], n[12], n[13]])
            }
            _ => return None,
        });
    }
    Some(out)
}

/// `rotate: 45deg` (the axis forms turn around z only).
pub fn parse_rotate(v: &[&Tok]) -> Option<f32> {
    match v {
        [t] => angle(t),
        [axis, t] if ident(axis).as_deref() == Some("z") => angle(t),
        [_, t] => angle(t).map(|_| 0.0),
        _ => None,
    }
}

pub fn parse_scale(v: &[&Tok]) -> Option<(f32, f32)> {
    let x = number(v.first()?)?;
    Some((x, v.get(1).map_or(Some(x), |t| number(t))?))
}

// ───────────────────────────── filters ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Filter<L> {
    Blur(L),
    /// What it is called, how much of it, and rows of a 3×4 colour matrix over straight red, green, blue and one.
    Colors(&'static str, f32, [[f32; 4]; 3]),
    Opacity(f32),
    /// Offset, blur and colour (`None`: currentcolor).
    Shadow(L, L, L, Option<Color>),
}

/// The filters that work on colours alone; the amount of the last is in degrees.
pub const TINTS: [&str; 7] = ["brightness", "contrast", "invert", "grayscale", "saturate", "sepia", "hue-rotate"];

/// One of `TINTS`, and how much of it: Filter Effects 1, 8.
pub fn tint<L>(name: &'static str, k: f32) -> Filter<L> {
    // Between the identity and a matrix whose rows are all `r`.
    let grey = |k: f32| -> [[f32; 4]; 3] {
        const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
        std::array::from_fn(|i| std::array::from_fn(|j| if j == 3 { 0.0 } else { LUMA[j] * k + if i == j { 1.0 - k } else { 0.0 } }))
    };
    let scale = |k: f32, add: f32| -> [[f32; 4]; 3] { std::array::from_fn(|i| std::array::from_fn(|j| if j == 3 { add } else if i == j { k } else { 0.0 })) };
    let rows = match name {
        "brightness" => scale(k, 0.0),
        "contrast" => scale(k, 0.5 - 0.5 * k),
        "invert" => scale(1.0 - 2.0 * k, k),
        "grayscale" => grey(k),
        "saturate" => grey(1.0 - k),
        "sepia" => {
            let s = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]];
            std::array::from_fn(|i| std::array::from_fn(|j| if j == 3 { 0.0 } else { s[i][j] * k + if i == j { 1.0 - k } else { 0.0 } }))
        }
        _ => {
            let (s, c) = k.to_radians().sin_cos();
            [
                [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928, 0.0],
                [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283, 0.0],
                [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072, 0.0],
            ]
        }
    };
    Filter::Colors(name, k, rows)
}

pub fn parse_filters(v: &[&Tok]) -> Option<Vec<Filter<Len>>> {
    let length = |t: &Tok| crate::css::parse_len(t);
    let mut out = Vec::new();
    for t in v {
        let Tok::Function(f, args) = t else { return None };
        let args = crate::cssx::simplify(args).unwrap_or_else(|| args.clone());
        let a: Vec<&Tok> = args.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        let name = f.to_ascii_lowercase();
        if name == "drop-shadow" {
            // Two or three lengths that stand together, and a colour before or after them.
            let lens: Vec<Len> = a.iter().filter_map(|t| length(t)).collect();
            let others: Vec<usize> = (0..a.len()).filter(|&i| length(a[i]).is_none()).collect();
            let color = match others[..] {
                [] => None,
                [i] if i == 0 || i + 1 == a.len() => parse_color(a[i])?,
                _ => return None,
            };
            if !(2..=3).contains(&lens.len()) || lens.get(2).is_some_and(crate::css::is_neg) {
                return None;
            }
            out.push(Filter::Shadow(lens[0], lens[1], *lens.get(2).unwrap_or(&Len::Px(0.0)), color));
            continue;
        }
        // The rest take one thing, which goes without saying.
        let one = match a[..] {
            [] => None,
            [t] => Some(t),
            _ => return None,
        };
        // An SVG filter by reference: the box shows without it.
        out.push(match (name.as_str(), TINTS.iter().find(|n| **n == name)) {
            ("blur", _) => Filter::Blur(one.map_or(Some(Len::Px(0.0)), |t| length(t).filter(|l| !crate::css::is_neg(l)))?),
            ("hue-rotate", Some(n)) => tint(n, one.map_or(Some(0.0), angle)?.to_degrees()),
            (_, n) => {
                let k = one.map_or(Some(1.0), number).filter(|k| *k >= 0.0)?;
                // There can be no more than all of these.
                let k = if matches!(name.as_str(), "invert" | "grayscale" | "sepia" | "opacity") { k.min(1.0) } else { k };
                if name == "opacity" { Filter::Opacity(k) } else { tint(n?, k) }
            }
        });
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Dodge,
    Burn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    /// plus-lighter.
    Plus,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

pub fn parse_blend(s: &str) -> Option<Blend> {
    Some(match s {
        "normal" => Blend::Normal,
        "hue" => Blend::Hue,
        "saturation" => Blend::Saturation,
        "color" => Blend::Color,
        "luminosity" => Blend::Luminosity,
        "multiply" => Blend::Multiply,
        "screen" => Blend::Screen,
        "overlay" => Blend::Overlay,
        "darken" => Blend::Darken,
        "lighten" => Blend::Lighten,
        "color-dodge" => Blend::Dodge,
        "color-burn" => Blend::Burn,
        "hard-light" => Blend::HardLight,
        "soft-light" => Blend::SoftLight,
        "difference" => Blend::Difference,
        "exclusion" => Blend::Exclusion,
        "plus-lighter" => Blend::Plus,
        _ => return None,
    })
}

fn blend_channel(mode: Blend, b: f32, s: f32) -> f32 {
    match mode {
        Blend::Normal => s,
        Blend::Multiply => b * s,
        Blend::Screen => b + s - b * s,
        Blend::Overlay => blend_channel(Blend::HardLight, s, b),
        Blend::Darken => b.min(s),
        Blend::Lighten => b.max(s),
        Blend::Dodge => if b == 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) },
        Blend::Burn => if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) },
        Blend::HardLight => if s <= 0.5 { b * 2.0 * s } else { blend_channel(Blend::Screen, b, 2.0 * s - 1.0) },
        Blend::SoftLight => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        Blend::Difference => (b - s).abs(),
        Blend::Exclusion => b + s - 2.0 * b * s,
        Blend::Plus => (b + s).min(1.0),
        // These go by the whole colour (see `blend_color`).
        Blend::Hue | Blend::Saturation | Blend::Color | Blend::Luminosity => s,
    }
}

/// The colour that `s` over `b` comes to. Compositing 1, 10.2: four of the modes take one thing from the one
/// and the rest from the other.
fn blend_color(mode: Blend, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    let lum = |c: [f32; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let sat = |c: [f32; 3]| c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
    let set_lum = |c: [f32; 3], l: f32| {
        let d = l - lum(c);
        let c = c.map(|v| v + d);
        let (low, high) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        let c = if low < 0.0 { c.map(|v| l + (v - l) * l / (l - low)) } else { c };
        if high > 1.0 { c.map(|v| l + (v - l) * (1.0 - l) / (high - l)) } else { c }
    };
    let set_sat = |c: [f32; 3], s: f32| {
        let (low, all) = (c[0].min(c[1]).min(c[2]), sat(c));
        c.map(|v| if all > 0.0 { (v - low) * s / all } else { 0.0 })
    };
    match mode {
        Blend::Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        Blend::Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        Blend::Color => set_lum(s, lum(b)),
        Blend::Luminosity => set_lum(b, lum(s)),
        _ => std::array::from_fn(|i| blend_channel(mode, b[i], s[i])),
    }
}

/// Everything about a box that is worked out on its finished picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Effects {
    pub transform: Vec<Step<Size>>,
    /// The separate `translate`, `rotate` (radians) and `scale` properties.
    pub translate: (Size, Size),
    pub rotate: f32,
    pub scale: (f32, f32),
    pub origin: (Size, Size),
    pub filter: Vec<Filter<f32>>,
    pub backdrop: Vec<Filter<f32>>,
    pub blend: Blend,
    /// `mask-image` with a gradient: the box shows as far as the gradient is opaque.
    pub mask: Option<Rc<Gradient>>,
}

impl Effects {
    pub fn none() -> Effects {
        Effects {
            transform: Vec::new(),
            translate: (Size::Px(0.0), Size::Px(0.0)),
            rotate: 0.0,
            scale: (1.0, 1.0),
            origin: (Size::Pct(50.0), Size::Pct(50.0)),
            filter: Vec::new(),
            backdrop: Vec::new(),
            blend: Blend::Normal,
            mask: None,
        }
    }

    pub fn moves(&self) -> bool {
        !self.transform.is_empty() || self.rotate != 0.0 || self.scale != (1.0, 1.0) || self.translate != (Size::Px(0.0), Size::Px(0.0))
    }

    /// Whether the box is painted as a picture of its own first.
    pub fn grouped(&self) -> bool {
        !self.filter.is_empty() || self.blend != Blend::Normal || self.mask.is_some()
    }

    /// The transform for a border box of this size, around its origin.
    pub fn matrix(&self, w: f32, h: f32) -> Matrix {
        let (ox, oy) = (self.origin.0.or0(w), self.origin.1.or0(h));
        let mut m = [1.0, 0.0, 0.0, 1.0, self.translate.0.or0(w), self.translate.1.or0(h)];
        if self.rotate != 0.0 {
            m = mul(&m, &rotation(self.rotate));
        }
        m = mul(&m, &[self.scale.0, 0.0, 0.0, self.scale.1, 0.0, 0.0]);
        for s in &self.transform {
            m = mul(&m, &s.matrix(w, h));
        }
        around(&m, ox, oy)
    }
}

// ───────────────────────────── backgrounds ─────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub enum BgImage {
    None,
    Url(Rc<str>),
    Gradient(Rc<Gradient>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BgSize<L> {
    Cover,
    Contain,
    /// Width and height; `Auto` keeps the image's proportions.
    Len(L, L),
}

/// The computed background layers. Each list is repeated to the length of `images`.
#[derive(Clone, Debug, PartialEq)]
pub struct Backgrounds {
    pub images: Vec<BgImage>,
    pub sizes: Vec<BgSize<Size>>,
    pub positions: Vec<(Size, Size)>,
    pub repeats: Vec<BgRepeat>,
    /// 0 border box, 1 padding box, 2 content box, 3 the box's text.
    pub clips: Vec<u8>,
    pub origins: Vec<u8>,
    /// See `ATTACHMENTS`.
    pub attach: Vec<u8>,
}

/// What a background keeps still against: the box, the window, or what is in the box.
pub const ATTACHMENTS: [&str; 3] = ["scroll", "fixed", "local"];

pub fn parse_attachment(s: &str) -> Option<u8> {
    ATTACHMENTS.iter().position(|a| *a == s).map(|i| i as u8)
}

impl Backgrounds {
    pub fn none() -> Backgrounds {
        Backgrounds {
            images: Vec::new(),
            sizes: vec![BgSize::Len(Size::Auto, Size::Auto)],
            positions: vec![(Size::Pct(0.0), Size::Pct(0.0))],
            repeats: vec![(Tile::Repeat, Tile::Repeat)],
            clips: vec![0],
            origins: vec![1],
            attach: vec![0],
        }
    }
    pub fn urls(&self) -> impl Iterator<Item = &Rc<str>> {
        self.images.iter().filter_map(|i| if let BgImage::Url(u) = i { Some(u) } else { None })
    }
    pub fn has_gradient(&self) -> bool {
        self.images.iter().any(|i| matches!(i, BgImage::Gradient(_)))
    }
}

/// One background layer as written; what is left out has its initial value.
pub struct Layer {
    pub image: BgImage,
    pub position: (Len, Len),
    pub size: BgSize<Len>,
    pub repeat: BgRepeat,
    pub clip: u8,
    pub origin: u8,
    pub attach: u8,
    pub color: Option<Option<Color>>,
}

pub fn parse_image(t: &Tok) -> Option<BgImage> {
    match t {
        Tok::Url(u) => Some(BgImage::Url(u.as_str().into())),
        Tok::Function(f, args) if f == "image-set" || f == "-webkit-image-set" => args.iter().find_map(|a| match a {
            Tok::Str(s) => Some(BgImage::Url(s.as_str().into())),
            a => parse_image(a),
        }),
        Tok::Function(..) => parse_gradient(t).map(|g| BgImage::Gradient(Rc::new(g))),
        Tok::Ident(s) if s.eq_ignore_ascii_case("none") => Some(BgImage::None),
        _ => None,
    }
}

pub fn parse_box(s: &str) -> Option<u8> {
    ["border-box", "padding-box", "content-box", "text"].iter().position(|b| *b == s).map(|i| i as u8)
}

pub fn parse_size(v: &[&Tok]) -> Option<BgSize<Len>> {
    let one = |t: &Tok| if ident(t).as_deref() == Some("auto") { Some(Len::Auto) } else { len_pct(t) };
    match v {
        [t] if ident(t).as_deref() == Some("cover") => Some(BgSize::Cover),
        [t] if ident(t).as_deref() == Some("contain") => Some(BgSize::Contain),
        [w] => Some(BgSize::Len(one(w)?, Len::Auto)),
        [w, h] => Some(BgSize::Len(one(w)?, one(h)?)),
        _ => None,
    }
}

pub fn parse_repeat(v: &[&Tok]) -> Option<BgRepeat> {
    match v {
        [t] => match ident(t)?.as_str() {
            "repeat-x" => Some((Tile::Repeat, Tile::No)),
            "repeat-y" => Some((Tile::No, Tile::Repeat)),
            k => Tile::parse(k).map(|t| (t, t)),
        },
        [x, y] => Some((Tile::parse(&ident(x)?)?, Tile::parse(&ident(y)?)?)),
        _ => None,
    }
}

/// Parse one comma-separated part of the `background` shorthand. Nothing may be given twice.
pub fn parse_layer(v: &[&Tok]) -> Option<Layer> {
    let (mut image, mut color, mut attach, mut repeat): (Option<BgImage>, _, _, Vec<&Tok>) = (None, None, None, Vec::new());
    let (mut pos, mut size, mut boxes): (Vec<&Tok>, Vec<&Tok>, Vec<u8>) = (Vec::new(), Vec::new(), Vec::new());
    let mut i = 0;
    while i < v.len() {
        let t = v[i];
        i += 1;
        let k = ident(t).unwrap_or_default();
        if matches!(t, Tok::Delim('/')) {
            while i < v.len() && size.len() < 2 && (matches!(ident(v[i]).as_deref(), Some("auto" | "cover" | "contain")) || len_pct(v[i]).is_some()) {
                size.push(v[i]);
                i += 1;
            }
            if size.is_empty() || pos.is_empty() {
                return None;
            }
        } else if let Some(img) = parse_image(t) {
            if image.replace(img).is_some() {
                return None;
            }
        } else if parse_repeat(&[t]).is_some() {
            repeat.push(t);
        } else if let Some(a) = parse_attachment(&k) {
            if attach.replace(a).is_some() {
                return None;
            }
        } else if let Some(b) = parse_box(&k) {
            boxes.push(b);
        } else if matches!(k.as_str(), "left" | "right" | "top" | "bottom" | "center") || len_pct(t).is_some() {
            // The parts of a position stand together.
            if !size.is_empty() {
                return None;
            }
            pos.push(t);
        } else if let Some(c) = parse_color(t) {
            if color.replace(c).is_some() {
                return None;
            }
        } else {
            return None;
        }
    }
    Some(Layer {
        image: image.unwrap_or(BgImage::None),
        position: if pos.is_empty() { (Len::Pct(0.0), Len::Pct(0.0)) } else { crate::css::bg_position(&pos)? },
        size: if size.is_empty() { BgSize::Len(Len::Auto, Len::Auto) } else { parse_size(&size)? },
        repeat: if repeat.is_empty() { (Tile::Repeat, Tile::Repeat) } else { parse_repeat(&repeat)? },
        origin: *boxes.first().unwrap_or(&1),
        clip: *boxes.last().unwrap_or(&0),
        attach: attach.unwrap_or(0),
        color,
    })
}

// ───────────────────────────── pixels ─────────────────────────────

/// Blur a rectangle of premultiplied pixels: three box blurs come close to a Gaussian.
pub fn blur(px: &mut [u32], w: usize, h: usize, sigma: f32) {
    let r = (sigma * 1.88 / 2.0).round() as usize;
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let mut line = vec![0u32; w.max(h)];
    let mut pass = |px: &mut [u32], start: usize, step: usize, n: usize| {
        for (i, l) in line[..n].iter_mut().enumerate() {
            *l = px[start + i * step];
        }
        let add = |s: &mut [u32; 4], p: u32| (0..4).for_each(|k| s[k] += p >> (24 - 8 * k) & 0xFF);
        let sub = |s: &mut [u32; 4], p: u32| (0..4).for_each(|k| s[k] -= p >> (24 - 8 * k) & 0xFF);
        let mut sum = [0u32; 4];
        // The edge pixel stands for everything past it.
        for i in 0..=2 * r {
            add(&mut sum, line[i.saturating_sub(r).min(n - 1)]);
        }
        let d = 2 * r as u32 + 1;
        for i in 0..n {
            px[start + i * step] = sum.iter().fold(0, |v, s| v << 8 | (s + d / 2) / d);
            add(&mut sum, line[(i + r + 1).min(n - 1)]);
            sub(&mut sum, line[i.saturating_sub(r)]);
        }
    };
    for _ in 0..3 {
        for y in 0..h {
            pass(px, y * w, 1, w);
        }
        for x in 0..w {
            pass(px, x, w, h);
        }
    }
}

/// Run a filter list over a picture of premultiplied pixels.
pub fn filter(px: &mut Vec<u32>, w: usize, h: usize, list: &[Filter<f32>]) {
    for f in list {
        match f {
            Filter::Blur(s) => blur(px, w, h, *s),
            Filter::Opacity(k) => px.iter_mut().for_each(|p| *p = scale_px(*p, *k)),
            Filter::Colors(_, _, m) => {
                let mut last = (0u32, 0u32);
                for p in px.iter_mut() {
                    if *p == last.0 {
                        *p = last.1;
                        continue;
                    }
                    let a = (*p >> 24) as f32;
                    let old = *p;
                    if a > 0.0 {
                        let c: [f32; 3] = std::array::from_fn(|k| (*p >> (16 - 8 * k) & 0xFF) as f32 / a);
                        *p = m.iter().fold(*p >> 24, |v, r| v << 8 | ((r[0] * c[0] + r[1] * c[1] + r[2] * c[2] + r[3]).clamp(0.0, 1.0) * a + 0.5) as u32);
                    }
                    last = (old, *p);
                }
            }
            Filter::Shadow(dx, dy, b, c) => {
                let c = c.unwrap_or(Color::BLACK);
                let (dx, dy) = (dx.round() as i32, dy.round() as i32);
                let mut under = vec![0u32; w * h];
                for y in 0..h as i32 {
                    for x in 0..w as i32 {
                        let (sx, sy) = (x - dx, y - dy);
                        if sx >= 0 && sy >= 0 && sx < w as i32 && sy < h as i32 {
                            let a = (px[sy as usize * w + sx as usize] >> 24) * c.a as u32 / 255;
                            let k = |v: u8| v as u32 * a / 255;
                            under[y as usize * w + x as usize] = a << 24 | k(c.r) << 16 | k(c.g) << 8 | k(c.b);
                        }
                    }
                }
                blur(&mut under, w, h, *b);
                for (u, p) in under.iter_mut().zip(px.iter()) {
                    *u = over(*u, *p);
                }
                *px = under;
            }
        }
    }
}

pub fn scale_px(p: u32, k: f32) -> u32 {
    if k >= 1.0 {
        return p;
    }
    let k = (k.max(0.0) * 256.0) as u32;
    (0..4).fold(0, |v, i| v << 8 | (p >> (24 - 8 * i) & 0xFF) * k >> 8)
}

/// Premultiplied source over destination.
#[inline]
pub fn over(dst: u32, src: u32) -> u32 {
    let ia = 255 - (src >> 24);
    if ia == 0 || dst == 0 {
        return src;
    }
    if ia == 255 {
        return dst;
    }
    (0..4).fold(0, |v, i| {
        let s = 24 - 8 * i;
        v << 8 | ((src >> s & 0xFF) + ((dst >> s & 0xFF) * ia + 127) / 255).min(255)
    })
}

pub fn over_blend(dst: u32, src: u32, mode: Blend) -> u32 {
    if mode == Blend::Normal {
        return over(dst, src);
    }
    let (sa, da) = ((src >> 24) as f32 / 255.0, (dst >> 24) as f32 / 255.0);
    if sa == 0.0 {
        return dst;
    }
    let a = sa + da - sa * da;
    let mut out = (a * 255.0 + 0.5) as u32;
    let parts = |p: u32| -> [f32; 3] { std::array::from_fn(|i| (p >> (16 - 8 * i) & 0xFF) as f32 / 255.0) };
    let (sp, dp) = (parts(src), parts(dst));
    let mixed = if da > 0.0 { blend_color(mode, dp.map(|v| (v / da).min(1.0)), sp.map(|v| (v / sa).min(1.0))) } else { [0.0; 3] };
    for i in 0..3 {
        let v = sp[i] * (1.0 - da) + dp[i] * (1.0 - sa) + sa * da * mixed[i];
        out = out << 8 | (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    }
    out
}

/// Draw a picture whose top left corner stands at `at` before `m` maps it onto the canvas.
pub fn composite(canvas: &mut Canvas, pic: &Canvas, at: (f32, f32), m: &Matrix, opacity: f32, mode: Blend) {
    let clip = canvas.clip();
    let (w, h) = (pic.w as i32, pic.h as i32);
    if m[..4] == IDENTITY[..4] {
        // Only moved: whole pixels are copied.
        let (dx, dy) = ((at.0 + m[4]).round() as i32, (at.1 + m[5]).round() as i32);
        for y in dy.max(clip.1)..(dy + h).min(clip.3) {
            for x in dx.max(clip.0)..(dx + w).min(clip.2) {
                let s = pic.px[((y - dy) * w + x - dx) as usize];
                if s != 0 {
                    let d = &mut canvas.px[y as usize * canvas.w + x as usize];
                    *d = over_blend(*d, scale_px(s, opacity), mode);
                }
            }
        }
        return;
    }
    let Some(inv) = invert(m) else { return };
    let r = map_rect(m, (at.0, at.1, at.0 + w as f32, at.1 + h as f32));
    let (xa, xb) = ((r.0.floor().max(clip.0 as f32)) as i32, (r.2.ceil().min(clip.2 as f32)) as i32);
    let (ya, yb) = ((r.1.floor().max(clip.1 as f32)) as i32, (r.3.ceil().min(clip.3 as f32)) as i32);
    // Shrinking takes several samples a pixel, or thin lines would drop out.
    let shrink = (inv[0].hypot(inv[1])).max(inv[2].hypot(inv[3]));
    let n = (shrink.ceil() as i32).clamp(1, 4);
    let get = |x: i32, y: i32| if x < 0 || y < 0 || x >= w || y >= h { 0 } else { pic.px[(y * w + x) as usize] };
    for y in ya..yb {
        for x in xa..xb {
            let mut sum = [0.0f32; 4];
            for k in 0..n * n {
                let (fx, fy) = (((k % n) as f32 + 0.5) / n as f32, ((k / n) as f32 + 0.5) / n as f32);
                let (u, v) = apply(&inv, x as f32 + fx, y as f32 + fy);
                let (u, v) = (u - at.0 - 0.5, v - at.1 - 0.5);
                if u <= -1.0 || v <= -1.0 || u >= w as f32 || v >= h as f32 {
                    continue;
                }
                let (u0, v0) = (u.floor(), v.floor());
                let (fu, fv) = (u - u0, v - v0);
                let (u0, v0) = (u0 as i32, v0 as i32);
                for (p, k) in [(get(u0, v0), (1.0 - fu) * (1.0 - fv)), (get(u0 + 1, v0), fu * (1.0 - fv)), (get(u0, v0 + 1), (1.0 - fu) * fv), (get(u0 + 1, v0 + 1), fu * fv)] {
                    if p != 0 {
                        (0..4).for_each(|i| sum[i] += (p >> (24 - 8 * i) & 0xFF) as f32 * k);
                    }
                }
            }
            if sum[0] > 0.0 {
                let k = opacity / (n * n) as f32;
                let s = sum.iter().fold(0u32, |v, c| v << 8 | (c * k + 0.5) as u32);
                let d = &mut canvas.px[y as usize * canvas.w + x as usize];
                *d = over_blend(*d, s, mode);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::paint::shots::*;

    /// A red box 40 by 20 whose untransformed corner is at (100, 100), transformed about that corner.
    #[track_caller]
    fn moved(transform: &str) -> (usize, usize, usize, usize) {
        shot(&format!("<div class=a style='left:100px;top:100px;width:40px;height:20px;background:#f00;transform-origin:0 0;{transform}'></div>")).bounds(RED).expect("nothing is painted")
    }

    #[test]
    fn angles_are_read_in_every_unit() {
        // CSS Values 4, 7.1: a quarter turn clockwise about the top left corner puts the box below and to the left.
        let quarter = (80, 100, 20, 40);
        for angle in ["90deg", "100grad", "0.25turn", "1.5707963rad", "-270deg"] {
            assert_eq!(moved(&format!("transform:rotate({angle})")), quarter, "{angle}");
            assert_eq!(moved(&format!("rotate:{angle}")), quarter, "{angle}");
        }
        assert_eq!(moved("transform:rotate(0)"), (100, 100, 40, 20));
        assert_eq!(moved("transform:rotate(180deg)"), (60, 80, 40, 20));
        // Turning about the axis that points out of the page is turning in the page.
        assert_eq!(moved("transform:rotateZ(90deg)"), quarter);
        assert_eq!(moved("transform:rotate3d(0, 0, 1, 90deg)"), quarter);
        assert_eq!(moved("transform:rotate3d(0, 0, 5, 0.25turn)"), quarter);
        assert_eq!(moved("rotate:z 90deg"), quarter);
        // An angle with no unit is no angle, and the declaration is dropped.
        assert_eq!(moved("transform:rotate(90)"), (100, 100, 40, 20));
    }

    #[test]
    fn matrices_and_skews_move_the_corners() {
        // CSS Transforms 1, 12: matrix(a, b, c, d, e, f) sends (x, y) to (ax + cy + e, bx + dy + f).
        // The edges of what is made larger or slanted are soft: within four of where they should be.
        let about = |style: &str, want: (usize, usize, usize, usize)| {
            let got = moved(style);
            assert!([(got.0, want.0), (got.1, want.1), (got.2, want.2), (got.3, want.3)].iter().all(|(g, w)| g.abs_diff(*w) <= 4), "{style}: {got:?}, not {want:?}");
        };
        assert_eq!(moved("transform:matrix(1, 0, 0, 1, 30, 40)"), (130, 140, 40, 20));
        about("transform:matrix(2, 0, 0, 3, 0, 0)", (100, 100, 80, 60));
        assert_eq!(moved("transform:matrix(0, 1, -1, 0, 0, 0)"), (80, 100, 20, 40));
        assert_eq!(moved("transform:matrix(-1, 0, 0, 1, 0, 0)"), (60, 100, 40, 20));
        // Of a matrix of sixteen, the part that lies in the page.
        about("transform:matrix3d(2, 0, 0, 0, 0, 3, 0, 0, 0, 0, 1, 0, 30, 40, 0, 1)", (130, 140, 80, 60));
        // Too few numbers are no matrix.
        assert_eq!(moved("transform:matrix(2, 0, 0, 3)"), (100, 100, 40, 20));
        // Skewed along x by 45 degrees, the bottom edge is 20 further right than the top.
        about("transform:skewX(45deg)", (100, 100, 60, 20));
        about("transform:skew(45deg)", (100, 100, 60, 20));
        about("transform:skewY(45deg)", (100, 100, 40, 60));
        about("transform:skew(0, 0.125turn)", (100, 100, 40, 60));
        let s = shot("<div class=a style='left:100px;top:100px;width:40px;height:20px;background:#f00;transform-origin:0 0;transform:skewX(45deg)'></div>");
        s.is(&[(103, 101, RED), (150, 101, WHITE), (103, 118, WHITE), (150, 118, RED)]);
        // Several are done from the right: moved, then made larger about the corner.
        about("transform:scale(2) translate(10px, 5px)", (120, 110, 80, 40));
        about("transform:translate(10px, 5px) scale(2)", (110, 105, 80, 40));
        about("translate:10px 5px;scale:2", (110, 105, 80, 40));
    }

    #[test]
    fn a_shadow_is_dropped_by_what_is_painted() {
        // Filter Effects 1, 7.5: drop-shadow paints the shape again, moved and in the colour given, under itself.
        let s = shot("<div class=a style='left:50px;top:50px;width:40px;height:40px;background:#f00;filter:drop-shadow(20px 10px 0 #00f)'></div>");
        s.is(&[(60, 60, RED), (88, 88, RED), (100, 80, BLUE), (80, 95, BLUE), (108, 98, BLUE), (112, 80, WHITE), (60, 45, WHITE), (95, 55, WHITE)]);
        // Only where there is something to cast it: a hole in the shape is a hole in the shadow.
        let s = shot("<div class=a style='left:50px;top:50px;width:40px;height:40px;border:5px solid #f00;filter:drop-shadow(60px 0 0 #00f)'></div>");
        s.is(&[(52, 70, RED), (112, 70, BLUE), (130, 70, WHITE), (157, 70, BLUE)]);
        // With no colour given it is that of the text.
        let s = shot("<div class=a style='left:50px;top:50px;width:40px;height:40px;background:#f00;color:#0f0;filter:drop-shadow(50px 0 0)'></div>");
        s.is(&[(120, 70, LIME)]);
        // Blurred, it fades outwards from its edge.
        let s = shot("<div class=a style='left:50px;top:50px;width:40px;height:40px;background:#f00;filter:drop-shadow(60px 0 6px #00f)'></div>");
        let (edge, inside) = (s.px(150, 70), s.px(130, 70));
        assert!(inside.2 == 255 && inside.0 < 60 && edge.0 > 60 && edge.0 < 250 && edge.2 == 255, "{inside:?} {edge:?}");
    }
}
