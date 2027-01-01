//! Properties few elements set, a table of them: what each is called, what it is at first and what
//! it may be. A box keeps only those that say something else, so that they cost the others nothing;
//! the ones that are inherited are kept apart from the rest and shared with what is inside.

use crate::css::{ident, len_pct, parse_color, parse_len, Color, Len, Prop, Tok, Val};
use crate::style::{Size, Style};
use std::rc::Rc;

/// A value, its lengths as written or in pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum R<L> {
    Word(&'static str),
    Text(Rc<str>),
    Len(L),
    Pair(L, L),
    Num(f32),
    /// `None` is the colour of the text.
    Color(Option<Color>),
}

/// What a property may be.
enum How {
    /// One of these words.
    W(&'static [&'static str]),
    /// A length or one of these words. May it be a percentage? Less than nothing?
    L(&'static [&'static str], bool, bool),
    /// A colour, or this word.
    C(&'static str),
    /// A whole number from 1.
    N,
    /// Words on their own, each at most once and told in this order, and words that go together.
    S(&'static [&'static str], &'static [&'static str]),
    /// See `own`.
    Own,
}
use How::*;

type Row = (Prop, &'static str, &'static str, How);

const SNAP: &[&str] = &["none", "start", "end", "center"];
const CHAIN: How = W(&["auto", "contain", "none"]);
const MARGIN: How = L(&[], false, true);
const PAD: How = L(&["auto"], true, false);

/// In the order of `css::Prop`; those from `TextAlignLast` on are inherited.
const ROWS: &[Row] = &[
    (Prop::ObjectPosition, "object-position", "50% 50%", Own),
    // How `aspect-ratio` was written: the style has what it comes to.
    (Prop::RatioOf, "", "", Own),
    (Prop::DecorationStyle, "text-decoration-style", "solid", W(&["solid", "double", "dotted", "dashed", "wavy"])),
    (Prop::DecorationColor, "text-decoration-color", "", C("")),
    (Prop::DecorationThickness, "text-decoration-thickness", "auto", L(&["auto", "from-font"], true, true)),
    (Prop::Resize, "resize", "none", W(&["none", "both", "horizontal", "vertical", "block", "inline"])),
    (Prop::Contain, "contain", "none", Own),
    (Prop::ContentVisibility, "content-visibility", "visible", W(&["visible", "auto", "hidden"])),
    (Prop::ContainWidth, "contain-intrinsic-width", "none", Own),
    (Prop::ContainHeight, "contain-intrinsic-height", "none", Own),
    (Prop::WillChange, "will-change", "auto", Own),
    (Prop::Isolation, "isolation", "auto", W(&["auto", "isolate"])),
    // What it is at first is in the browser's own sheet (see `__computed`).
    (Prop::UnicodeBidi, "unicode-bidi", "", W(&["normal", "embed", "isolate", "bidi-override", "isolate-override", "plaintext"])),
    (Prop::BackgroundBlend, "background-blend-mode", "normal", Own),
    (Prop::ColumnFill, "column-fill", "balance", W(&["balance", "auto"])),
    (Prop::ScrollBehavior, "scroll-behavior", "auto", W(&["auto", "smooth"])),
    (Prop::SnapType, "scroll-snap-type", "none", Own),
    (Prop::SnapAlign, "scroll-snap-align", "none", Own),
    (Prop::SnapStop, "scroll-snap-stop", "normal", W(&["normal", "always"])),
    (Prop::ScrollMarginTop, "scroll-margin-top", "0px", MARGIN),
    (Prop::ScrollMarginRight, "scroll-margin-right", "0px", MARGIN),
    (Prop::ScrollMarginBottom, "scroll-margin-bottom", "0px", MARGIN),
    (Prop::ScrollMarginLeft, "scroll-margin-left", "0px", MARGIN),
    (Prop::ScrollPaddingTop, "scroll-padding-top", "auto", PAD),
    (Prop::ScrollPaddingRight, "scroll-padding-right", "auto", PAD),
    (Prop::ScrollPaddingBottom, "scroll-padding-bottom", "auto", PAD),
    (Prop::ScrollPaddingLeft, "scroll-padding-left", "auto", PAD),
    (Prop::OverscrollX, "overscroll-behavior-x", "auto", CHAIN),
    (Prop::OverscrollY, "overscroll-behavior-y", "auto", CHAIN),
    (Prop::OverflowAnchor, "overflow-anchor", "auto", W(&["auto", "none"])),
    (Prop::ScrollbarGutter, "scrollbar-gutter", "auto", S(&["auto"], &["stable", "both-edges"])),
    (Prop::TouchAction, "touch-action", "auto", Own),
    (Prop::DecorationBreak, "box-decoration-break", "slice", W(&["slice", "clone"])),
    (Prop::FieldSizing, "field-sizing", "fixed", W(&["fixed", "content"])),
    (Prop::UserModify, "-webkit-user-modify", "read-only", W(&["read-only", "read-write", "read-write-plaintext-only"])),
    (Prop::UserDrag, "-webkit-user-drag", "auto", W(&["auto", "none", "element"])),
    (Prop::TextAlignLast, "text-align-last", "auto", W(&["auto", "start", "end", "left", "right", "center", "justify"])),
    (Prop::TextJustify, "text-justify", "auto", W(&["auto", "none", "inter-word", "inter-character"])),
    (Prop::UnderlineOffset, "text-underline-offset", "auto", L(&["auto"], true, true)),
    (Prop::UnderlinePosition, "text-underline-position", "auto", Own),
    (Prop::SkipInk, "text-decoration-skip-ink", "auto", W(&["auto", "none", "all"])),
    (Prop::TextWrapStyle, "text-wrap-style", "auto", W(&["auto", "balance", "pretty", "stable"])),
    (Prop::TabSize, "tab-size", "8", Own),
    (Prop::Hyphens, "hyphens", "manual", W(&["manual", "none", "auto"])),
    (Prop::HyphenateCharacter, "hyphenate-character", "auto", Own),
    (Prop::LineBreak, "line-break", "auto", W(&["auto", "loose", "normal", "strict", "anywhere"])),
    // A mark of a list that is a string, after a quotation mark, or the name of one that is not known.
    (Prop::ListMark, "", "", Own),
    (Prop::CaretColor, "caret-color", "auto", C("auto")),
    (Prop::AccentColor, "accent-color", "auto", C("auto")),
    (Prop::ColorScheme, "color-scheme", "normal", Own),
    (Prop::ScrollbarColor, "scrollbar-color", "auto", Own),
    (Prop::ImageRendering, "image-rendering", "auto", W(&["auto", "pixelated", "crisp-edges", "-webkit-optimize-contrast"])),
    (Prop::ImageOrientation, "image-orientation", "from-image", W(&["from-image", "none"])),
    (Prop::Orphans, "orphans", "2", N),
    (Prop::Widows, "widows", "2", N),
    (Prop::TextRendering, "text-rendering", "auto", W(&["auto", "optimizespeed", "optimizelegibility", "geometricprecision"])),
    (Prop::TextSizeAdjust, "text-size-adjust", "auto", Own),
    (Prop::FontSmoothing, "-webkit-font-smoothing", "auto", W(&["auto", "none", "antialiased", "subpixel-antialiased"])),
    (Prop::TapHighlight, "-webkit-tap-highlight-color", "rgba(0, 0, 0, 0.18)", C("")),
    (Prop::TextFillColor, "-webkit-text-fill-color", "", C("")),
    (Prop::TextStrokeWidth, "-webkit-text-stroke-width", "0px", L(&[], false, false)),
    (Prop::TextStrokeColor, "-webkit-text-stroke-color", "", C("")),
    (Prop::PrintColorAdjust, "print-color-adjust", "economy", W(&["economy", "exact"])),
    (Prop::ForcedColorAdjust, "forced-color-adjust", "auto", W(&["auto", "none", "preserve-parent-color"])),
    (Prop::RubyPosition, "ruby-position", "over", W(&["over", "under"])),
];

pub fn known(p: Prop) -> bool {
    row(p).is_some()
}

/// Is what the two say differently only seen in how they are painted?
pub fn only_paint(a: &Style, b: &Style) -> bool {
    use Prop::*;
    let same = |a: &Few, b: &Few| {
        a.0 == b.0 || [a, b].iter().flat_map(|f| f.0.iter().flat_map(|l| l.iter())).all(|(p, _)| {
            a.get(*p) == b.get(*p)
                || matches!(p, ObjectPosition | DecorationStyle | DecorationColor | DecorationThickness | BackgroundBlend | UnderlineOffset | UnderlinePosition | SkipInk | CaretColor | AccentColor | ScrollbarColor | ImageRendering | TextFillColor | TextStrokeWidth | TextStrokeColor)
        })
    };
    same(&a.rare, &b.rare) && same(&a.rare_down, &b.rare_down)
}

/// Set a property of `out` to what lies `t` of the way from `a` to `b`, if there is anything between.
pub fn between(out: &mut Style, a: &Style, b: &Style, p: Prop, t: f32) -> bool {
    use crate::anim::{mix, mix_color, mix_size};
    let first = |st: &Style| match st.said(p) {
        Some(v) => Some(v.clone()),
        None if matches!(row(p)?.3, C("")) => Some(R::Color(Some(st.color))),
        None if p == Prop::ObjectPosition => Some(R::Pair(Size::Pct(50.0), Size::Pct(50.0))),
        None if p == Prop::TextStrokeWidth => Some(R::Len(Size::Px(0.0))),
        None => None,
    };
    let (Some(x), Some(y)) = (first(a), first(b)) else { return false };
    let to = match (&x, &y) {
        (R::Color(x), R::Color(y)) => R::Color(Some(mix_color(x.unwrap_or(a.color), y.unwrap_or(b.color), t))),
        (R::Num(x), R::Num(y)) => R::Num(mix(*x, *y, t)),
        (R::Len(x), R::Len(y)) => match mix_size(*x, *y, t) {
            Some(l) => R::Len(l),
            None => return false,
        },
        (R::Pair(x, y), R::Pair(z, w)) => match (mix_size(*x, *z, t), mix_size(*y, *w, t)) {
            (Some(x), Some(y)) => R::Pair(x, y),
            _ => return false,
        },
        _ => return false,
    };
    slot(out, p).set(p, Some(to));
    true
}

/// The row of a property, if it is one of these.
fn row(p: Prop) -> Option<&'static Row> {
    (p as usize).checked_sub(Prop::ObjectPosition as usize).and_then(|i| ROWS.get(i))
}

pub fn inherits(p: Prop) -> bool {
    p as usize >= Prop::TextAlignLast as usize && row(p).is_some()
}

/// The names these have had.
fn now(name: &str) -> &str {
    match name {
        "-webkit-text-size-adjust" | "-webkit-print-color-adjust" | "-webkit-box-decoration-break" => &name[8..],
        _ => name,
    }
}

pub fn longhand(name: &str) -> Option<Prop> {
    let name = now(name);
    ROWS.iter().find(|r| r.1 == name && !name.is_empty()).map(|r| r.0)
}

/// The names of all of them.
pub fn names() -> impl Iterator<Item = &'static str> {
    ROWS.iter().map(|r| r.1).filter(|n| !n.is_empty())
}

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// What a shorthand of these stands for.
pub fn longhands(name: &str) -> Option<Vec<Prop>> {
    use Prop::*;
    Some(match name {
        "text-decoration" => vec![TextDecoration, DecorationThickness, DecorationStyle, DecorationColor],
        "contain-intrinsic-size" => vec![ContainWidth, ContainHeight],
        "overscroll-behavior" => vec![OverscrollX, OverscrollY],
        "scroll-margin" => vec![ScrollMarginTop, ScrollMarginRight, ScrollMarginBottom, ScrollMarginLeft],
        "scroll-padding" => vec![ScrollPaddingTop, ScrollPaddingRight, ScrollPaddingBottom, ScrollPaddingLeft],
        "text-wrap" => vec![TextWrapMode, TextWrapStyle],
        "-webkit-text-stroke" => vec![TextStrokeWidth, TextStrokeColor],
        _ => return None,
    })
}

/// Words of a list, each at most once, in the order of the list.
fn some(v: &[&Tok], of: &[&str]) -> Option<Vec<usize>> {
    let mut at = Vec::new();
    for t in v {
        let k = ident(t)?;
        let i = of.iter().position(|w| *w == k)?;
        if at.contains(&i) {
            return None;
        }
        at.push(i);
    }
    at.sort_unstable();
    (!at.is_empty()).then_some(at)
}

fn together(at: &[usize], of: &[&str]) -> String {
    at.iter().map(|&i| of[i]).collect::<Vec<_>>().join(" ")
}

/// Read the value of one of these properties.
fn read(row: &Row, v: &[&Tok]) -> Option<R<Len>> {
    let word = if v.len() == 1 { ident(v[0]) } else { None };
    let one_of = |of: &[&'static str]| word.as_deref().and_then(|k| of.iter().find(|w| **w == k)).map(|w| R::Word(w));
    match row.3 {
        W(of) => one_of(of),
        L(of, share, less) => one_of(of).or_else(|| {
            let [t] = v else { return None };
            let l = if share { len_pct(t) } else { parse_len(t) }?;
            (less || !crate::css::is_neg(&l)).then_some(R::Len(l))
        }),
        C(auto) => one_of(&[auto]).or_else(|| if let [t] = v { parse_color(t).map(R::Color) } else { None }),
        N => match v {
            [Tok::Num(n, true)] if *n >= 1.0 => Some(R::Num(*n)),
            _ => None,
        },
        S(alone, joined) => one_of(alone).or_else(|| some(v, joined).filter(|at| at[0] == 0).map(|at| R::Text(together(&at, joined).into()))),
        Own => own(row.0, v, word.as_deref().unwrap_or("")),
    }
}

/// Those that are like no other.
fn own(p: Prop, v: &[&Tok], k: &str) -> Option<R<Len>> {
    let text = |s: String| Some(R::Text(s.into()));
    match p {
        // Unlike `background-position`, never three values (CSS Images 3, 5.5).
        Prop::ObjectPosition if v.len() != 3 => crate::css::bg_position(v).map(|(x, y)| R::Pair(x, y)),
        // Sizing 4, 5.1: `auto` is for what the box was when it was last laid out with what is in it.
        Prop::ContainWidth | Prop::ContainHeight => match v {
            [t] if k != "none" => parse_len(t).filter(|l| !crate::css::is_neg(l)).map(R::Len),
            [_] => Some(R::Word("none")),
            [a, t] if ident(a).as_deref() == Some("auto") => match own(p, &[*t], ident(t).as_deref().unwrap_or(""))? {
                R::Len(l) => Some(R::Pair(Len::Auto, l)),
                _ => Some(R::Text("auto none".into())),
            },
            _ => None,
        },
        Prop::Contain => {
            const PARTS: [&str; 5] = ["size", "inline-size", "layout", "style", "paint"];
            match k {
                "none" => return Some(R::Word("none")),
                "strict" => return Some(R::Word("strict")),
                "content" => return Some(R::Word("content")),
                _ => {}
            }
            let at = some(v, &PARTS).filter(|a| !a.starts_with(&[0, 1]))?;
            match at[..] {
                [0, 2, 3, 4] => Some(R::Word("strict")),
                [2, 3, 4] => Some(R::Word("content")),
                _ => text(together(&at, &PARTS)),
            }
        }
        Prop::WillChange => {
            if k == "auto" {
                return Some(R::Word("auto"));
            }
            let names: Option<Vec<String>> = v.split(|t| matches!(t, Tok::Comma)).map(|p| if let [t] = p { ident(t) } else { None }).collect();
            names.filter(|n| !n.iter().any(|n| matches!(n.as_str(), "auto" | "all" | "none" | "will-change" | "initial" | "inherit" | "unset"))).and_then(|n| text(n.join(", ")))
        }
        Prop::BackgroundBlend => {
            let modes: Option<Vec<String>> = v.split(|t| matches!(t, Tok::Comma)).map(|p| if let [t] = p { ident(t).filter(|k| k != "plus-lighter" && crate::effects::parse_blend(k).is_some()) } else { None }).collect();
            modes.and_then(|m| text(m.join(", ")))
        }
        Prop::SnapType => {
            let axis = ["none", "x", "y", "block", "inline", "both"].into_iter().find(|w| ident(v[0]).as_deref() == Some(w))?;
            match v.get(1).map(|t| ident(t)) {
                None => Some(R::Word(axis)),
                Some(Some(how)) if v.len() == 2 && axis != "none" => match how.as_str() {
                    "mandatory" => text(format!("{axis} mandatory")),
                    "proximity" => Some(R::Word(axis)),
                    _ => None,
                },
                _ => None,
            }
        }
        Prop::SnapAlign => {
            let all: Option<Vec<&str>> = v.iter().map(|t| SNAP.iter().copied().find(|w| ident(t).as_deref() == Some(w))).collect();
            match all?[..] {
                [a] => Some(R::Word(a)),
                [a, b] if a == b => Some(R::Word(a)),
                [a, b] => text(format!("{a} {b}")),
                _ => None,
            }
        }
        Prop::TouchAction => {
            const WAYS: [&str; 7] = ["pan-x", "pan-left", "pan-right", "pan-y", "pan-up", "pan-down", "pinch-zoom"];
            if let Some(w) = ["auto", "none", "manipulation"].into_iter().find(|w| *w == k) {
                return Some(R::Word(w));
            }
            let at = some(v, &WAYS)?;
            let few = |from: usize| at.iter().filter(|i| (from..from + 3).contains(*i)).count() < 2;
            if few(0) && few(3) { text(together(&at, &WAYS)) } else { None }
        }
        Prop::UnderlinePosition => {
            const WHERE: [&str; 4] = ["from-font", "under", "left", "right"];
            if k == "auto" {
                return Some(R::Word("auto"));
            }
            let at = some(v, &WHERE)?;
            if at.starts_with(&[0, 1]) || at.ends_with(&[2, 3]) { None } else { text(together(&at, &WHERE)) }
        }
        Prop::TabSize => match v {
            [Tok::Num(n, _)] if *n >= 0.0 => Some(R::Num(*n)),
            [t] => parse_len(t).filter(|l| !crate::css::is_neg(l)).map(R::Len),
            _ => None,
        },
        Prop::HyphenateCharacter => match v {
            [Tok::Str(s)] => text(crate::computed::quoted(s)),
            _ if k == "auto" => Some(R::Word("auto")),
            _ => None,
        },
        Prop::ColorScheme => {
            if k == "normal" {
                return Some(R::Word("normal"));
            }
            let mut names = v.iter().map(|t| if let Tok::Ident(s) = t { Some(s.clone()) } else { None }).collect::<Option<Vec<_>>>()?;
            // `only` stands at an end, and is told at the end.
            let only = names.iter().filter(|n| n.eq_ignore_ascii_case("only")).count();
            if only > 0 {
                let last = names.len() - 1;
                let at = names.iter().position(|n| n.eq_ignore_ascii_case("only")).filter(|&i| only == 1 && last > 0 && (i == 0 || i == last))?;
                let word = names.remove(at);
                names.push(word);
            }
            if names.iter().any(|n| n.eq_ignore_ascii_case("normal")) { None } else { text(names.join(" ")) }
        }
        Prop::ScrollbarColor => match v {
            _ if k == "auto" => Some(R::Word("auto")),
            [a, b] => {
                let told = |t: &Tok| parse_color(t).map(|c| c.map_or("currentcolor".to_string(), crate::computed::color));
                text(format!("{} {}", told(a)?, told(b)?))
            }
            _ => None,
        },
        Prop::TextSizeAdjust => match v {
            _ if k == "auto" => Some(R::Word("auto")),
            _ if k == "none" => Some(R::Len(Len::Pct(100.0))),
            [Tok::Pct(p)] if *p >= 0.0 => Some(R::Len(Len::Pct(*p))),
            _ => None,
        },
        _ => None,
    }
}

/// Read a declaration of one of these properties, or of a shorthand of them. `None`: it is none of them.
pub fn parse(name: &str, v: &[&Tok], out: &mut Vec<(Prop, Val)>) -> Option<bool> {
    use Prop as P;
    if let Some(p) = longhand(name) {
        return Some(row(p).and_then(|r| read(r, v)).map(|r| out.push((p, Val::Rare(r)))).is_some());
    }
    Some(match name {
        "contain-intrinsic-size" => {
            // Each of the two may have an `auto` before it.
            let n = if ident(v[0]).as_deref() == Some("auto") { 2 } else { 1 };
            let (w, h) = if v.len() > n { v.split_at(n) } else { (v, v) };
            parse("contain-intrinsic-width", w, out) == Some(true) && parse("contain-intrinsic-height", h, out) == Some(true)
        }
        // One value for both, or one each.
        "overscroll-behavior" => v.len() <= 2 && parse("overscroll-behavior-x", &v[..1], out) == Some(true) && parse("overscroll-behavior-y", &v[v.len() - 1..], out) == Some(true),
        "scroll-margin" | "scroll-padding" => {
            let at = |i: usize| match v.len() {
                1 => 0,
                2 => i % 2,
                3 => [0, 1, 2, 1][i],
                _ => i,
            };
            v.len() <= 4 && SIDES.iter().enumerate().all(|(i, s)| parse(&format!("{name}-{s}"), &[v[at(i)]], out) == Some(true))
        }
        "text-decoration" => {
            let mut lines = Vec::new();
            let (mut style, mut thick, mut color) = (R::Word("solid"), R::Word("auto"), R::Color(None));
            let mut seen = [false; 3];
            for t in v {
                let one = [*t];
                let try_row = |p: P| row(p).and_then(|r| read(r, &one));
                let (i, to, val) = if matches!(ident(t).as_deref(), Some("none" | "underline" | "overline" | "line-through" | "blink" | "spelling-error" | "grammar-error")) {
                    lines.push(*t);
                    continue;
                } else if let Some(s) = try_row(P::DecorationStyle) {
                    (0, &mut style, s)
                } else if let Some(l) = try_row(P::DecorationThickness) {
                    (1, &mut thick, l)
                } else if let Some(c) = try_row(P::DecorationColor) {
                    (2, &mut color, c)
                } else {
                    return Some(false);
                };
                if std::mem::replace(&mut seen[i], true) {
                    return Some(false);
                }
                *to = val;
            }
            let Some(bits) = decoration_lines(&lines) else { return Some(false) };
            out.extend([(P::TextDecoration, Val::Bits(bits)), (P::DecorationThickness, Val::Rare(thick)), (P::DecorationStyle, Val::Rare(style)), (P::DecorationColor, Val::Rare(color))]);
            true
        }
        "text-wrap" => {
            let (mut mode, mut style) = (None, None);
            for t in v {
                let k = ident(t);
                match k.as_deref() {
                    Some("wrap" | "nowrap") if mode.is_none() => mode = Some(k.as_deref() == Some("wrap")),
                    _ if style.is_none() => match row(P::TextWrapStyle).and_then(|r| read(r, &[*t])) {
                        Some(s) => style = Some(s),
                        None => return Some(false),
                    },
                    _ => return Some(false),
                }
            }
            out.extend([(P::TextWrapMode, Val::Bool(mode.unwrap_or(true))), (P::TextWrapStyle, Val::Rare(style.unwrap_or(R::Word("auto"))))]);
            true
        }
        "-webkit-text-stroke" => {
            let (mut wide, mut color) = (None, None);
            for t in v {
                match (crate::css::border_width(t), parse_color(t)) {
                    (Some(Val::Len(l)), _) if wide.is_none() => wide = Some(l),
                    (None, Some(c)) if color.is_none() => color = Some(c),
                    _ => return Some(false),
                }
            }
            out.extend([(P::TextStrokeWidth, Val::Rare(R::Len(wide.unwrap_or(Len::Px(0.0))))), (P::TextStrokeColor, Val::Rare(R::Color(color.unwrap_or(None))))]);
            true
        }
        _ => return None,
    })
}

/// The lines over, under and through text, a bit for each. No words are `none`.
pub fn decoration_lines(v: &[&Tok]) -> Option<u8> {
    let mut bits = 0u8;
    for t in v {
        let bit = match ident(t).as_deref() {
            Some("none") if v.len() == 1 => 0,
            Some("underline") => 1,
            Some("overline") => 2,
            Some("line-through") => 4,
            Some("blink") => 8,
            _ => return None,
        };
        if bit != 0 && bits & bit != 0 {
            return None;
        }
        bits |= bit;
    }
    Some(bits & 7)
}

/// What a box says of these properties, where it is not what they are at first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Few(Option<Rc<Vec<(Prop, R<Size>)>>>);

impl Few {
    pub fn get(&self, p: Prop) -> Option<&R<Size>> {
        self.0.as_ref()?.iter().find(|e| e.0 == p).map(|e| &e.1)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
    fn set(&mut self, p: Prop, to: Option<R<Size>>) {
        if self.get(p) == to.as_ref() {
            return;
        }
        let list = Rc::make_mut(self.0.get_or_insert_with(Rc::default));
        list.retain(|e| e.0 != p);
        if let Some(to) = to {
            let at = list.partition_point(|e| (e.0 as usize) < p as usize);
            list.insert(at, (p, to));
        }
        if list.is_empty() {
            self.0 = None;
        }
    }
}

impl Style {
    /// What is said of one of these properties, if it is not what it is at first.
    pub fn said(&self, p: Prop) -> Option<&R<Size>> {
        if inherits(p) { self.rare_down.get(p) } else { self.rare.get(p) }
    }
    pub fn say(&mut self, p: Prop, to: Option<R<Size>>) {
        slot(self, p).set(p, to);
    }
    /// The word or words said, and nothing for what it is at first.
    pub fn word(&self, p: Prop) -> &str {
        match self.said(p) {
            Some(R::Word(w)) => w,
            Some(R::Text(w)) => w,
            _ => "",
        }
    }
    /// The colour said, if it is not the word that stands for none or the text's own.
    pub fn tint(&self, p: Prop) -> Option<Color> {
        match self.said(p) {
            Some(R::Color(c)) => Some(c.unwrap_or(self.color)),
            _ => None,
        }
    }
    pub fn count(&self, p: Prop) -> f32 {
        match self.said(p) {
            Some(R::Num(n)) => *n,
            _ => row(p).and_then(|r| r.2.parse().ok()).unwrap_or(0.0),
        }
    }
    /// Is this among what `contain` says, or what `content-visibility` brings with it?
    pub fn contains(&self, what: &str) -> bool {
        if self.rare.is_empty() {
            return false;
        }
        let cut = match self.word(Prop::ContentVisibility) {
            "hidden" => true,
            "auto" => what != "size",
            _ => false,
        };
        cut || match self.word(Prop::Contain) {
            "strict" => true,
            "content" => what != "size",
            words => words.split(' ').any(|w| w == what),
        }
    }
    /// How wide or high a box is that does not go by what is in it.
    pub fn instead(&self, axis: usize) -> Option<f32> {
        match self.said([Prop::ContainWidth, Prop::ContainHeight][axis]) {
            Some(R::Len(l) | R::Pair(_, l)) => Some(l.or0(0.0)),
            _ => None,
        }
    }
    /// What shows at the end of a line that is broken within a word.
    pub fn hyphen(&self) -> std::borrow::Cow<'_, str> {
        match self.word(Prop::HyphenateCharacter).strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            Some(s) => s.replace('\\', "").into(),
            None => "-".into(),
        }
    }
    /// Is what is in it left unpainted?
    pub fn veils(&self) -> bool {
        !self.rare.is_empty() && self.word(Prop::ContentVisibility) == "hidden"
    }
    /// Is it painted dark, as the browser's own sheet would have it dark if the page says it can be?
    /// Chrome shows pages light unless the system asks for dark; `only dark` and `dark` alone are dark.
    pub fn dark(&self) -> bool {
        let words = self.word(Prop::ColorScheme);
        !words.is_empty() && words.split(' ').any(|w| w.eq_ignore_ascii_case("dark")) && !words.split(' ').any(|w| w.eq_ignore_ascii_case("light"))
    }
}

fn slot(st: &mut Style, p: Prop) -> &mut Few {
    if inherits(p) { &mut st.rare_down } else { &mut st.rare }
}

pub fn copy(st: &mut Style, from: &Style, p: Prop) {
    slot(st, p).set(p, from.said(p).cloned());
}

pub fn apply(st: &mut Style, p: Prop, v: &R<Len>, size: &dyn Fn(&Len) -> Size) {
    let Some(row) = row(p) else { return };
    let v = match v {
        R::Word(w) => R::Word(w),
        R::Text(t) => R::Text(t.clone()),
        R::Len(l) => R::Len(size(l)),
        R::Pair(a, b) => R::Pair(size(a), size(b)),
        R::Num(n) => R::Num(*n),
        R::Color(c) => R::Color(*c),
    };
    let first = match &v {
        R::Word(w) => *w == row.2,
        R::Color(None) => row.2.is_empty(),
        R::Color(Some(_)) => false,
        v => told(v, st) == row.2,
    };
    slot(st, p).set(p, if first { None } else { Some(v) });
}

fn told(v: &R<Size>, st: &Style) -> String {
    use crate::computed::{color, size};
    match v {
        R::Word(w) => w.to_string(),
        R::Text(t) => t.to_string(),
        R::Len(l) => size(*l, "auto"),
        R::Pair(a, b) => format!("{} {}", size(*a, "auto"), size(*b, "auto")),
        R::Num(n) => crate::computed::num(*n),
        R::Color(c) => color(c.unwrap_or(st.color)),
    }
}

/// What `getComputedStyle` says of one of these, or of a shorthand of them.
pub fn computed(st: &Style, name: &str) -> Option<String> {
    let part = |n: &str| computed(st, n).unwrap_or_default();
    let pair = |a: String, b: String| if a == b { a } else { format!("{a} {b}") };
    if let Some(p) = longhand(name) {
        let first = row(p)?.2;
        return Some(match st.said(p) {
            Some(R::Word("auto")) | None if p == Prop::CaretColor => crate::computed::color(st.color),
            Some(v) => told(v, st),
            None if p == Prop::UnicodeBidi => "normal".to_string(),
            None if first.is_empty() => crate::computed::color(st.color),
            None => first.to_string(),
        });
    }
    Some(match name {
        "text-decoration" => {
            let parts = [crate::computed::decoration_lines(st.text_decoration), part("text-decoration-thickness"), part("text-decoration-style"), crate::computed::color(st.tint(Prop::DecorationColor).unwrap_or(st.color))];
            let own = crate::computed::color(st.color);
            let said: Vec<String> = parts.into_iter().filter(|p| !matches!(p.as_str(), "none" | "auto" | "solid") && *p != own).collect();
            if said.is_empty() { "none".to_string() } else { said.join(" ") }
        }
        "contain-intrinsic-size" => pair(part("contain-intrinsic-width"), part("contain-intrinsic-height")),
        "overscroll-behavior" => pair(part("overscroll-behavior-x"), part("overscroll-behavior-y")),
        "scroll-margin" | "scroll-padding" => crate::computed::sides(SIDES.map(|s| part(&format!("{name}-{s}")))),
        "text-wrap" => match (st.white_space.wraps(), part("text-wrap-style")) {
            (true, s) if s == "auto" => "wrap".to_string(),
            (true, s) => s,
            (false, s) if s == "auto" => "nowrap".to_string(),
            (false, s) => format!("nowrap {s}"),
        },
        "-webkit-text-stroke" => format!("{} {}", part("-webkit-text-stroke-width"), part("-webkit-text-stroke-color")),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_are_in_the_order_of_the_properties() {
        for (i, r) in ROWS.iter().enumerate() {
            assert_eq!(r.0 as usize, Prop::ObjectPosition as usize + i, "{}", r.1);
            assert!(r.1.is_empty() || longhand(r.1) == Some(r.0));
        }
        assert_eq!(Prop::ObjectPosition as usize + ROWS.len(), Prop::Custom as usize);
        assert!(inherits(Prop::TabSize) && !inherits(Prop::Resize) && !inherits(Prop::Custom) && !inherits(Prop::Display));
    }

    #[test]
    fn a_box_keeps_only_what_is_not_as_at_first() {
        let mut st = Style::initial();
        let plain = |l: &Len| if let Len::Px(v) = l { Size::Px(*v) } else { Size::Auto };
        apply(&mut st, Prop::TabSize, &R::Num(8.0), &plain);
        apply(&mut st, Prop::ScrollMarginTop, &R::Len(Len::Px(0.0)), &plain);
        assert!(st.rare.is_empty() && st.rare_down.is_empty());
        apply(&mut st, Prop::TabSize, &R::Num(4.0), &plain);
        apply(&mut st, Prop::Hyphens, &R::Word("none"), &plain);
        assert_eq!((st.count(Prop::TabSize), st.word(Prop::Hyphens), st.count(Prop::Orphans)), (4.0, "none", 2.0));
        let inside = Style::inherit(&st);
        assert_eq!(inside.count(Prop::TabSize), 4.0);
        apply(&mut st, Prop::TabSize, &R::Num(8.0), &plain);
        apply(&mut st, Prop::Hyphens, &R::Word("manual"), &plain);
        assert!(st.rare_down.is_empty());
    }
}
