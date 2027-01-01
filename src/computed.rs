//! Styles as scripts see them: what `getComputedStyle` says of each property.

use crate::anim::Ease;
use crate::css::{self, Break, Color, Display, GradientKind, Len, Reach, Tile, Tok};
use crate::effects::{BgImage, BgSize, Blend, Effects, Filter, ATTACHMENTS};
use crate::gridcss::{Bound, GridLine, Part, Template, Times, Track};
use crate::style::{LineH, Size, Style, VAlignC};
use std::rc::Rc;

const BOXES: [&str; 4] = ["border-box", "padding-box", "content-box", "text"];

fn kebab(debug: String) -> String {
    let mut out = String::new();
    for (i, c) in debug.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// A number in six digits, as many as Chrome writes.
pub fn num(v: f32) -> String {
    if v == v.round() && v.abs() < 1e9 {
        return (v as i64).to_string();
    }
    let after = (5 - v.abs().log10().floor() as i32).clamp(0, 12) as usize;
    let s = format!("{v:.after$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

fn px(v: f32) -> String {
    format!("{}px", num(v))
}

/// A length the layout came to, which Chrome keeps in 64ths of a pixel.
fn laid(v: f32) -> String {
    px((v * 64.0 + 0.05).floor() / 64.0)
}

/// A share of something that is chosen from several, as it might have been written.
fn chosen(s: &crate::style::Share, outside: bool) -> String {
    use crate::cssx::Choice;
    let plain = || match (s.px, s.pct) {
        (v, 0.0) => px(v),
        (0.0, p) => format!("{}%", num(p)),
        (v, p) => format!("{}% {} {}", num(p), if v < 0.0 { '-' } else { '+' }, px(v.abs())),
    };
    let Some((how, by, of)) = &s.pick else { return plain() };
    let list: Vec<String> = of.iter().map(|s| chosen(s, false)).collect();
    let mut out = match how {
        Choice::Sum => list.join(" + "),
        how => format!("{}({})", match how { Choice::Min => "min", Choice::Max => "max", _ => "clamp" }, list.join(", ")),
    };
    let bare = *by == 1.0 && *how != Choice::Sum && s.px == 0.0 && s.pct == 0.0;
    if *by != 1.0 {
        out = format!("({} * {out})", num(*by));
    }
    if s.px != 0.0 || s.pct != 0.0 {
        out = format!("{} + {out}", plain());
    }
    if outside && !bare { format!("calc({out})") } else { out }
}

pub fn size(s: Size, auto: &str) -> String {
    match s {
        Size::Auto => auto.to_string(),
        Size::Px(v) => px(v),
        Size::Pct(p) => format!("{}%", num(p)),
        Size::Pick(i) => chosen(&crate::style::share(i), true),
        Size::Calc(v, p) => format!("calc({}% {} {})", num(p), if v < 0.0 { '-' } else { '+' }, px(v.abs())),
        Size::Min => "min-content".to_string(),
        Size::Max => "max-content".to_string(),
        Size::Fit => "fit-content".to_string(),
        Size::Content => "content".to_string(),
    }
}

/// An alignment with the word that says whether it is safe, if any.
fn safely(safety: u8, how: &str) -> String {
    format!("{}{how}", ["", "safe ", "unsafe "][usize::from(safety.min(2))])
}

pub fn color(c: Color) -> String {
    if c.a == 255 {
        format!("rgb({}, {}, {})", c.r, c.g, c.b)
    } else {
        // Two digits, unless they would stand for another amount.
        let a = c.a as f32 / 255.0;
        let short = (a * 100.0).round() / 100.0;
        let a = if (short * 255.0).round() as u8 == c.a { short } else { (a * 1000.0).round() / 1000.0 };
        format!("rgba({}, {}, {}, {a})", c.r, c.g, c.b)
    }
}


fn list<T>(items: &[T], f: impl Fn(&T) -> String) -> String {
    items.iter().map(f).collect::<Vec<_>>().join(", ")
}


/// What the layout made of a box, for values that depend on it.
#[derive(Default)]
pub struct Used {
    /// Width and height as `box-sizing` has them; none for a box in a line of text.
    pub size: Option<(f32, f32)>,
    /// The border box.
    pub outer: (f32, f32),
    pub margin: [f32; 4],
    pub padding: [f32; 4],
    pub tracks: Option<crate::layout::Tracks>,
}

/// One value for each side, as short as it can be said.
pub fn sides(v: [String; 4]) -> String {
    let n = if v[3] != v[1] { 4 } else if v[2] != v[0] { 3 } else if v[1] != v[0] { 2 } else { 1 };
    v[..n].join(" ")
}

fn len(l: Len) -> String {
    match l {
        Len::Px(v) => px(v),
        Len::Em(v) => format!("{v}em"),
        Len::Rem(v) => format!("{v}rem"),
        Len::Pct(v) => format!("{v}%"),
        Len::Vw(v) => format!("{v}vw"),
        Len::Vh(v) => format!("{v}vh"),
        Len::Calc(_) | Len::Auto | Len::Min | Len::Max | Len::Fit | Len::Content => "auto".to_string(),
    }
}

fn gradient(g: &css::Gradient) -> String {
    let mut parts = Vec::new();
    let at = match g.at {
        (Len::Pct(x), Len::Pct(y)) if x == 50.0 && y == 50.0 => String::new(),
        (x, y) => format!("at {} {}", len(x), len(y)),
    };
    let first = match g.kind {
        GradientKind::Linear => match g.corner {
            Some((0, 1)) => String::new(),
            Some((x, y)) => {
                let words = [["top", "", "bottom"][(y + 1) as usize], ["left", "", "right"][(x + 1) as usize]];
                format!("to {}", words.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "))
            }
            None if g.angle == 180.0 => String::new(),
            None => format!("{}deg", g.angle),
        },
        GradientKind::Conic if g.angle != 0.0 => format!("from {}deg {at}", g.angle),
        GradientKind::Conic => at,
        GradientKind::Radial => {
            let reach = match g.reach {
                Reach::ClosestSide => "closest-side".to_string(),
                Reach::FarthestSide => "farthest-side".to_string(),
                Reach::ClosestCorner => "closest-corner".to_string(),
                Reach::FarthestCorner => String::new(),
                Reach::Len(a, _) if g.circle => len(a),
                Reach::Len(a, b) => format!("{} {}", len(a), len(b)),
            };
            let circle = if g.circle && !matches!(g.reach, Reach::Len(..)) { "circle" } else { "" };
            [circle, &reach, &at].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
        }
    };
    if !first.is_empty() {
        parts.push(first.trim_end().to_string());
    }
    parts.extend(g.stops.iter().map(|(c, at)| match at {
        Some(Len::Pct(p)) if g.kind == GradientKind::Conic => format!("{} {}deg", color(*c), p * 3.6),
        Some(l) => format!("{} {}", color(*c), len(*l)),
        None => color(*c),
    }));
    let name = match g.kind {
        GradientKind::Linear => "linear",
        GradientKind::Radial => "radial",
        GradientKind::Conic => "conic",
    };
    format!("{}{name}-gradient({})", if g.repeating { "repeating-" } else { "" }, parts.join(", "))
}

fn filters(list: &[Filter<f32>], text: Color) -> String {
    if list.is_empty() {
        return "none".to_string();
    }
    let one = |f: &Filter<f32>| match f {
        Filter::Blur(r) => format!("blur({})", px(*r)),
        Filter::Opacity(o) => format!("opacity({})", num(*o)),
        Filter::Shadow(x, y, blur, c) => format!("drop-shadow({} {} {} {})", color(c.unwrap_or(text)), px(*x), px(*y), px(*blur)),
        Filter::Colors(name, k, _) => format!("{name}({}{})", num(*k), if *name == "hue-rotate" { "deg" } else { "" }),
    };
    list.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// A name as it is written in a style sheet (CSSOM 2.1).
pub fn ident(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        let early = i == 0 || (i == 1 && name.starts_with('-'));
        if c.is_control() || (c.is_ascii_digit() && early) {
            out.push_str(&format!("\\{:x} ", c as u32));
        } else if !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii()) || name == "-" {
            out.extend(['\\', c]);
        } else {
            out.push(c);
        }
    }
    out
}

fn names_at(names: &[(Rc<str>, i32)], line: i32) -> String {
    format!("[{}]", names.iter().filter(|n| n.1 == line).map(|(n, _)| ident(n)).collect::<Vec<_>>().join(" "))
}

/// Grid 1, 7.2.6: the tracks as they came out, with the names of the lines between them.
fn tracks_used(t: &Template<Size>, used: &crate::layout::Tracks, a: usize) -> String {
    let (sizes, names) = (&used.at[a], t.names_for(used.repeats[a]));
    if used.lent[a] {
        return std::iter::once("subgrid".to_string()).chain((0..=sizes.len() as i32).map(|i| names_at(&names, i))).collect::<Vec<_>>().join(" ");
    }
    let mut out: Vec<String> = Vec::new();
    for i in 0..=sizes.len() {
        let line = i as i32 - used.before[a] as i32;
        if !t.subgrid && names.iter().any(|n| n.1 == line) {
            out.push(names_at(&names, line));
        }
        out.extend(sizes.get(i).map(|s| px(s.1)));
    }
    if sizes.is_empty() { "none".to_string() } else { out.join(" ") }
}

/// A track list as its style has it.
fn tracks(t: &Template<Size>) -> String {
    fn all(parts: &[Part], list: &[Track<Size>], t: &Template<Size>) -> String {
        let one = |p: &Part| match p {
            Part::Names(n) if n.is_empty() && !t.subgrid => None,
            Part::Names(n) => Some(format!("[{}]", n.iter().map(|n| ident(n)).collect::<Vec<_>>().join(" "))),
            Part::Track(i) => list.get(*i).map(track),
            Part::Repeat(Times::N(n), inner) => Some(format!("repeat({n}, {})", all(inner, list, t))),
            Part::Repeat(Times::Auto(fit), inner) => Some(format!("repeat({}, {})", if *fit { "auto-fit" } else { "auto-fill" }, all(inner, t.repeat.as_ref().map_or(&[], |r| &r.tracks), t))),
        };
        parts.iter().filter_map(one).collect::<Vec<_>>().join(" ")
    }
    match all(&t.parts, &t.tracks, t) {
        list if t.subgrid => format!("subgrid {list}").trim_end().to_string(),
        list if list.is_empty() => "none".to_string(),
        list => list,
    }
}

fn track(t: &Track<Size>) -> String {
    let one = |b: &Bound<Size>| match b {
        Bound::Len(l) => size(*l, "auto"),
        Bound::Fr(n) => format!("{n}fr"),
        Bound::Auto => "auto".to_string(),
        Bound::Min => "min-content".to_string(),
        Bound::Max => "max-content".to_string(),
        Bound::Fit(l) => format!("fit-content({})", size(*l, "auto")),
    };
    let (a, b) = (one(&t.min), one(&t.max));
    if a == b || (a == "auto" && b.ends_with("fr")) || b.starts_with("fit-content") { b } else { format!("minmax({a}, {b})") }
}

pub fn line(l: &GridLine) -> String {
    match l {
        GridLine::Auto => "auto".to_string(),
        GridLine::Line(n) => n.to_string(),
        GridLine::Span(n) => format!("span {n}"),
        GridLine::Named(name, n) => format!("{n} {}", ident(name)),
        // The shortest way of saying it: a span of one is not written.
        GridLine::Until(name, 1) => format!("span {}", ident(name)),
        GridLine::Until(name, n) => format!("span {n} {}", ident(name)),
        GridLine::Area(name) => ident(name),
    }
}

/// Tokens as text again.
pub fn text(toks: &[Tok]) -> String {
    let mut out = String::new();
    for t in toks {
        match t {
            Tok::Ident(s) => out.push_str(s),
            Tok::Function(name, args) => out.push_str(&format!("{name}({})", text(args))),
            Tok::At(s) => out.push_str(&format!("@{s}")),
            Tok::Hash(s) => out.push_str(&format!("#{s}")),
            Tok::Str(s) => out.push_str(&quoted(s)),
            Tok::BadStr => {}
            Tok::Url(u) => out.push_str(&format!("url({})", quoted(u))),
            Tok::Num(n, _) => out.push_str(&n.to_string()),
            Tok::Pct(n) => out.push_str(&format!("{n}%")),
            Tok::Dim(n, unit) => out.push_str(&format!("{n}{unit}")),
            Tok::Delim(c) => out.push(*c),
            Tok::Ws => out.push(' '),
            Tok::Colon => out.push(':'),
            Tok::Semi => out.push(';'),
            Tok::Comma => out.push(','),
            Tok::Curly(l) => out.push_str(&format!("{{{}}}", text(l))),
            Tok::Square(l) => out.push_str(&format!("[{}]", text(l))),
            Tok::Paren(l) => out.push_str(&format!("({})", text(l))),
        }
    }
    out
}

/// The name of a family: in quotes unless it can be one word without them, or has them already.
pub fn family(f: &str) -> String {
    let plain = !f.is_empty() && !f.starts_with(|c: char| c.is_ascii_digit()) && !f.starts_with("--") && f.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii());
    if plain || (f.starts_with('"') && crate::webfont::generic(f.trim_matches('"'))) { f.to_string() } else { quoted(f) }
}

/// The lines over, under and through text.
pub fn decoration_lines(bits: u8) -> String {
    let on: Vec<&str> = [(1, "underline"), (2, "overline"), (4, "line-through")].into_iter().filter(|(bit, _)| bits & bit != 0).map(|(_, n)| n).collect();
    if on.is_empty() { "none".to_string() } else { on.join(" ") }
}

fn ease(e: &Ease) -> String {
    match e {
        e if *e == crate::anim::EASE => "ease".to_string(),
        Ease::Linear => "linear".to_string(),
        Ease::Cubic(a, b, c, d) => match (a, b, c, d) {
            (0.42, 0.0, 1.0, 1.0) => "ease-in".to_string(),
            (0.0, 0.0, 0.58, 1.0) => "ease-out".to_string(),
            (0.42, 0.0, 0.58, 1.0) => "ease-in-out".to_string(),
            _ => format!("cubic-bezier({}, {}, {}, {})", num(*a), num(*b), num(*c), num(*d)),
        },
        Ease::Steps(n, start, end) => format!("steps({n}{})", match (start, end) {
            (true, false) => ", start",
            (true, true) => ", jump-both",
            (false, false) => ", jump-none",
            (false, true) => "",
        }),
        Ease::Points(list) => format!("linear({})", self::list(list, |(x, y)| format!("{} {}%", num(*y), num(x * 100.0)))),
    }
}

fn which(w: &crate::anim::Which) -> String {
    match w {
        crate::anim::Which::All => "all".to_string(),
        crate::anim::Which::None => "none".to_string(),
        crate::anim::Which::Props(n, _) => n.to_string(),
    }
}

fn secs(t: &f32) -> String {
    format!("{}s", num(t / 1000.0))
}

const WAYS: [&str; 4] = ["normal", "reverse", "alternate", "alternate-reverse"];
const FILLS: [&str; 4] = ["none", "forwards", "backwards", "both"];

/// The `transition` or `animation` shorthand: of each, what is not as it is at first. Lists that are
/// not of a length cannot be said in one.
fn moves(s: &crate::anim::Spec, transition: bool) -> String {
    let n = if transition { s.which.len() } else { s.names.len() };
    let even = if transition { [s.t_time.len(), s.t_ease.len(), s.t_delay.len()].iter().all(|l| *l == n) } else { [s.time.len(), s.ease.len(), s.delay.len(), s.count.len(), s.direction.len(), s.fill.len(), s.paused.len()].iter().all(|l| *l == n) };
    if !even {
        return String::new();
    }
    let one = |i: usize| {
        let (time, e, delay) = if transition { (s.t_time[i], &s.t_ease[i], s.t_delay[i]) } else { (s.time[i], &s.ease[i], s.delay[i]) };
        let mut parts = Vec::new();
        if transition && s.which[i] != crate::anim::Which::All {
            parts.push(which(&s.which[i]));
        }
        // With a delay the time is said too, or it would be taken for it.
        if time != 0.0 || delay != 0.0 {
            parts.push(secs(&time));
        }
        if *e != crate::anim::EASE {
            parts.push(ease(e));
        }
        if delay != 0.0 {
            parts.push(secs(&delay));
        }
        if !transition {
            if s.count[i] != 1.0 {
                parts.push(count(&s.count[i]));
            }
            parts.extend([(WAYS[usize::from(s.direction[i] & 3)], "normal"), (FILLS[usize::from(s.fill[i] & 3)], "none"), (if s.paused[i] { "paused" } else { "" }, "")].iter().filter(|p| p.0 != p.1).map(|p| p.0.to_string()));
            parts.extend(s.names[i].as_deref().map(ident));
        }
        if parts.is_empty() { if transition { "all" } else { "none" }.to_string() } else { parts.join(" ") }
    };
    (0..n).map(one).collect::<Vec<_>>().join(", ")
}

fn count(c: &f32) -> String {
    if c.is_finite() { num(*c) } else { "infinite".to_string() }
}

pub fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn image(i: &BgImage) -> String {
    match i {
        BgImage::None => "none".to_string(),
        BgImage::Url(u) => format!("url({})", quoted(u)),
        BgImage::Gradient(g) => gradient(g),
    }
}

fn repeat(r: &css::BgRepeat) -> String {
    match *r {
        (Tile::Repeat, Tile::No) => "repeat-x".to_string(),
        (Tile::No, Tile::Repeat) => "repeat-y".to_string(),
        (x, y) if x == y => x.name().to_string(),
        (x, y) => format!("{} {}", x.name(), y.name()),
    }
}

fn bg_size(s: &BgSize<Size>) -> String {
    match s {
        BgSize::Cover => "cover".to_string(),
        BgSize::Contain => "contain".to_string(),
        BgSize::Len(Size::Auto, Size::Auto) => "auto".to_string(),
        BgSize::Len(w, h) => format!("{} {}", size(*w, "auto"), size(*h, "auto")),
    }
}

const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-right", "bottom-left"];

/// Serialise one property of a computed style, as getComputedStyle reports it. `used` asks for a
/// layout: only for values that cannot be told without one.
pub fn value(st: &Style, prop: &str, used: &mut dyn FnMut() -> Option<Used>) -> Option<String> {
    if prop.starts_with("--") {
        return st.vars.get(prop).or_else(|| st.local_vars.get(prop)).map(|v| text(v).trim().to_string());
    }
    // Those that go by the direction of the text stand for others.
    match css::logical(prop) {
        Some([one]) => return value(st, one, used),
        Some(all) => {
            let parts: Vec<String> = all.iter().map(|p| value(st, p, used).unwrap_or_default()).collect();
            return Some(match &parts[..] {
                [a, b] if a == b => a.clone(),
                // Nothing says two different borders in one.
                _ if matches!(prop, "border-inline" | "border-block") => String::new(),
                all => all.join(" "),
            });
        }
        None => {}
    }
    let shown = !matches!(st.display, Display::None | Display::Contents);
    match prop {
        "width" | "height" if shown => {
            if let Some((w, h)) = used().and_then(|u| u.size) {
                return Some(laid(if prop == "width" { w } else { h }));
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            let i = side(prop)?;
            let own = if prop.starts_with('m') { st.margin[i] } else { st.padding[i] };
            if let (false, true, Some(u)) = (matches!(own, Size::Px(_)), shown, if shown && !matches!(own, Size::Px(_)) { used() } else { None }) {
                return Some(laid(if prop.starts_with('m') { u.margin[i] } else { u.padding[i] }));
            }
        }
        "grid-template-columns" | "grid-template-rows" if matches!(st.display, Display::Grid | Display::InlineGrid) => {
            let i = usize::from(prop.ends_with("rows"));
            let own = [&st.grid_columns, &st.grid_rows][i];
            let u = used().and_then(|u| u.tracks);
            return Some(u.map_or_else(|| tracks(own), |t| tracks_used(own, &t, i)));
        }
        "transform" if !st.fx.transform.is_empty() => {
            // The other transform properties and the origin have answers of their own.
            let fx = Effects { translate: (Size::Px(0.0), Size::Px(0.0)), rotate: 0.0, scale: (1.0, 1.0), origin: (Size::Px(0.0), Size::Px(0.0)), ..(*st.fx).clone() };
            let (w, h) = if fx.matrix(0.0, 0.0) == fx.matrix(1000.0, 1000.0) { (0.0, 0.0) } else { used().map_or((0.0, 0.0), |u| u.outer) };
            let m = fx.matrix(w, h).map(|v| ((v * 1e6).round() / 1e6 + 0.0).to_string());
            return Some(format!("matrix({})", m.join(", ")));
        }
        "transform-origin" => {
            let (x, y) = st.fx.origin;
            let (w, h) = if matches!((x, y), (Size::Px(_), Size::Px(_))) || !shown { (0.0, 0.0) } else { used().map_or((0.0, 0.0), |u| u.outer) };
            return Some(format!("{} {}", px(x.or0(w)), px(y.or0(h))));
        }
        _ => {}
    }
    // Shorthands, from their parts.
    let mut part = |p: &str| value(st, p, used).unwrap_or_default();
    match prop {
        "margin" | "padding" => return Some(sides(["top", "right", "bottom", "left"].map(|s| part(&format!("{prop}-{s}"))))),
        "border-width" | "border-style" | "border-color" => {
            let what = &prop[7..];
            return Some(sides(["top", "right", "bottom", "left"].map(|s| part(&format!("border-{s}-{what}")))));
        }
        "border" => {
            let all = ["border-width", "border-style", "border-color"].map(&mut part);
            return Some(if all.iter().any(|v| v.replace("rgb(", "").split(')').next().is_some_and(|v| v.contains(' ') && !v.contains(','))) { String::new() } else { all.join(" ") });
        }
        "border-top" | "border-right" | "border-bottom" | "border-left" => return Some(["width", "style", "color"].map(|k| part(&format!("{prop}-{k}"))).join(" ")),
        "border-radius" => {
            let along = |r: &[Size; 4]| sides(r.map(|r| size(r, "0px")));
            return Some(match &st.radius_down {
                Some(down) => format!("{} / {}", along(&st.radius), along(down)),
                None => along(&st.radius),
            });
        }
        "inset" => return Some(sides(["top", "right", "bottom", "left"].map(&mut part))),
        "outline" => return Some(["outline-width", "outline-style", "outline-color"].map(&mut part).join(" ")),
        "column-rule" => return Some(["column-rule-width", "column-rule-style", "column-rule-color"].map(&mut part).into_iter().filter(|p| p != "none").collect::<Vec<_>>().join(" ")),
        "columns" => return Some(format!("{} {}", part("column-width"), part("column-count")).replace("auto auto", "auto").replace("auto ", "").replace(" auto", "")),
        "flex" => return Some(["flex-grow", "flex-shrink", "flex-basis"].map(&mut part).join(" ")),
        "flex-flow" => return Some(["flex-direction", "flex-wrap"].map(&mut part).join(" ")),
        "gap" | "grid-gap" => {
            let (a, b) = (part("row-gap"), part("column-gap"));
            return Some(if a == b { a } else { format!("{a} {b}") });
        }
        // Nothing is said where no value of the shorthand does.
        "grid" | "grid-template" | "grid-column" | "grid-row" | "grid-area" => {
            // Tracks are told as they are written; those of a grid that has no template, as they came out.
            let parts: Vec<String> = crate::gridcss::longhands(prop)?.iter().map(|p| value(st, p, &mut || None).filter(|v| v != "none").unwrap_or_else(|| part(p))).collect();
            return Some(crate::gridcss::together(prop, &parts).unwrap_or_default());
        }
        "list-style" => return Some(["list-style-position", "list-style-image", "list-style-type"].map(&mut part).join(" ")),
        "font-variant" => return Some(crate::look::variant_written(&st.look)),
        "font-synthesis" => return Some(crate::look::synthesis_written(&st.look)),
        // There is no such value for what `font` cannot say.
        "font" if *st.look != (crate::look::Look { sets: [0, st.look.sets[1] & 1, 0, 0, 0, 0, 0, 0, st.look.sets[8], st.look.sets[9], st.look.sets[10], 0], lean: st.look.lean, wider: st.look.wider, palette: st.look.palette.clone(), ..Default::default() })
            || crate::look::width_word(st.look.wider + 10000).is_none() => return Some(String::new()),
        "font" => {
            let wide = crate::look::width_word(st.look.wider + 10000).unwrap_or("normal");
            let parts = [part("font-style"), if st.look.sets[1] == 1 { "small-caps" } else { "normal" }.to_string(), part("font-weight"), wide.to_string(), part("font-size")];
            let line = Some(part("line-height")).filter(|l| l != "normal").map(|l| format!(" / {l}")).unwrap_or_default();
            return Some(format!("{}{line} {}", parts.iter().filter(|p| !matches!(p.as_str(), "normal" | "400")).cloned().collect::<Vec<_>>().join(" "), part("font-family")));
        }
        "background" => {
            let bg = &st.bg;
            let n = bg.images.len().max(1);
            let one = |i: usize| {
                let of = |l: &[u8], names: &[&str]| names[usize::from(l[i % l.len()]) % names.len()].to_string();
                let (at, by) = (bg.positions[i % bg.positions.len()], bg.sizes[i % bg.sizes.len()]);
                let parts = [
                    bg.images.get(i).map_or("none".to_string(), image), repeat(&bg.repeats[i % bg.repeats.len()]), of(&bg.attach, &ATTACHMENTS), format!("{} {} /", size(at.0, "0%"), size(at.1, "0%")),
                    bg_size(&by), of(&bg.origins, &BOXES), of(&bg.clips, &BOXES),
                ];
                // The colour is that of the last one.
                format!("{}{}", if i + 1 == n { format!("{} ", color(st.background_color)) } else { String::new() }, parts.join(" "))
            };
            return Some((0..n).map(one).collect::<Vec<_>>().join(", "));
        }
        "transition" => return Some(moves(&st.anim, true)),
        "animation" => return Some(moves(&st.anim, false)),
        _ => {}
    }
    plain(st, prop)
}

fn side(p: &str) -> Option<usize> {
    ["top", "right", "bottom", "left"].iter().position(|s| p.contains(s))
}

/// A property whose value is in the style as it is.
fn plain(st: &Style, prop: &str) -> Option<String> {
    // What drawings are styled with.
    if let Some(v) = crate::svgcss::computed(st, prop) {
        return Some(v);
    }
    Some(match prop {
        "clip-path" => match &st.clip {
            Some((false, by)) => format!("inset({})", sides(by.map(|s| size(s, "auto")))),
            _ => "none".to_string(),
        },
        "clip" => match &st.clip {
            Some((true, by)) => format!("rect({})", by.map(|s| size(s, "auto")).join(", ")),
            _ => "auto".to_string(),
        },
        "container-type" => ["normal", "inline-size", "size"][st.container_type.min(2) as usize].to_string(),
        "container-name" => st.container_name.as_deref().unwrap_or("none").to_string(),
        "container" => match (st.container_name.as_deref().unwrap_or("none"), st.container_type) {
            (name, 0) => name.to_string(),
            (name, kind) => format!("{name} / {}", if kind == 1 { "inline-size" } else { "size" }),
        },
        "display" if st.flow_root && st.display == Display::Block => "flow-root".to_string(),
        "display" => st.display.name().to_string(),
        "position" => st.position.name().to_string(),
        "float" | "css-float" => st.float.name().to_string(),
        "clear" => st.clear.name().to_string(),
        "transition-duration" => list(&st.anim.t_time, secs),
        "transition-delay" => list(&st.anim.t_delay, secs),
        "transition-property" => list(&st.anim.which, which),
        "transition-timing-function" => list(&st.anim.t_ease, ease),
        "animation-timing-function" => list(&st.anim.ease, ease),
        "animation-direction" => list(&st.anim.direction, |d| WAYS[usize::from(d & 3)].to_string()),
        "animation-fill-mode" => list(&st.anim.fill, |f| FILLS[usize::from(f & 3)].to_string()),
        "animation-name" => list(&st.anim.names, |n| n.as_deref().map_or("none".to_string(), ident)),
        "animation-duration" => list(&st.anim.time, secs),
        "animation-delay" => list(&st.anim.delay, secs),
        "animation-iteration-count" => list(&st.anim.count, count),
        "animation-play-state" => list(&st.anim.paused, |p| if *p { "paused" } else { "running" }.to_string()),
        "pointer-events" => if st.pointer_events { "auto" } else { "none" }.to_string(),
        "visibility" => st.visibility.name().to_string(),
        "cursor" => st.cursor.name().to_string(),
        "user-select" | "-webkit-user-select" => st.user_select.name().to_string(),
        "overflow" if st.overflow_x != st.overflow_y => format!("{} {}", st.overflow_x.name(), st.overflow_y.name()),
        "overflow" | "overflow-x" => st.overflow_x.name().to_string(),
        "overflow-y" => st.overflow_y.name().to_string(),
        "scrollbar-width" => if st.no_bars { "none" } else if st.thin_bars { "thin" } else { "auto" }.to_string(),
        "white-space" => st.white_space.name().to_string(),
        "white-space-collapse" => css::KEPT[st.white_space.parts().0].to_string(),
        "text-wrap-mode" => if st.white_space.wraps() { "wrap" } else { "nowrap" }.to_string(),
        "word-break" => st.word_break.name().to_string(),
        "overflow-wrap" | "word-wrap" => st.overflow_wrap.name().to_string(),
        "text-align" => st.text_align.name().to_string(),
        "text-transform" => st.text_transform.name().to_string(),
        "z-index" => st.z_index.map(|z| z.to_string()).unwrap_or("auto".into()),
        "color" => color(st.color),
        "background-color" => color(st.background_color),
        "background-image" if st.bg.images.is_empty() => "none".to_string(),
        "background-image" => list(&st.bg.images, image),
        "background-repeat" => list(&st.bg.repeats, repeat),
        "background-position" => list(&st.bg.positions, |p| format!("{} {}", size(p.0, "0%"), size(p.1, "0%"))),
        "background-position-x" => list(&st.bg.positions, |p| size(p.0, "0%")),
        "background-position-y" => list(&st.bg.positions, |p| size(p.1, "0%")),
        "background-size" => list(&st.bg.sizes, bg_size),
        "background-clip" | "-webkit-background-clip" => list(&st.bg.clips, |c| BOXES[*c as usize & 3].to_string()),
        "background-origin" => list(&st.bg.origins, |c| BOXES[*c as usize & 3].to_string()),
        "background-attachment" => list(&st.bg.attach, |a| ATTACHMENTS[usize::from(*a) % 3].to_string()),
        "transform" | "list-style-image" => "none".to_string(),
        "translate" => match st.fx.translate {
            (Size::Px(x), Size::Px(y)) if x == 0.0 && y == 0.0 => "none".to_string(),
            (x, Size::Px(y)) if y == 0.0 => size(x, "0px"),
            (x, y) => format!("{} {}", size(x, "0px"), size(y, "0px")),
        },
        "rotate" => if st.fx.rotate == 0.0 { "none".to_string() } else { format!("{}deg", (st.fx.rotate.to_degrees() * 1000.0).round() / 1000.0) },
        "scale" => match st.fx.scale {
            (x, y) if x == 1.0 && y == 1.0 => "none".to_string(),
            (x, y) if x == y => x.to_string(),
            (x, y) => format!("{x} {y}"),
        },
        "filter" | "-webkit-filter" => filters(&st.fx.filter, st.color),
        "backdrop-filter" | "-webkit-backdrop-filter" => filters(&st.fx.backdrop, st.color),
        "mix-blend-mode" => match st.fx.blend {
            Blend::Dodge => "color-dodge".to_string(),
            Blend::Burn => "color-burn".to_string(),
            Blend::Plus => "plus-lighter".to_string(),
            b => kebab(format!("{b:?}")),
        },
        "box-shadow" if st.box_shadow.is_empty() => "none".to_string(),
        "box-shadow" => list(&st.box_shadow, |s| format!("{} {} {} {} {}{}", color(s.color), px(s.x), px(s.y), px(s.blur), px(s.spread), if s.inset { " inset" } else { "" })),
        "flex-direction" => st.flex_direction.name().to_string(),
        "flex-wrap" => if st.flex_wrap_reverse { "wrap-reverse" } else if st.flex_wrap { "wrap" } else { "nowrap" }.to_string(),
        "flex-grow" => st.flex_grow.to_string(),
        "flex-shrink" => st.flex_shrink.to_string(),
        "flex-basis" => size(st.flex_basis, "auto"),
        "order" => st.order.to_string(),
        "justify-content" => safely(st.safety[3], st.justify_content.name()),
        "align-content" => safely(st.safety[0], st.align_content.name()),
        "align-items" => safely(st.safety[1], st.align_items.name()),
        "justify-items" => safely(st.safety[4], st.justify_items.name()),
        "align-self" => safely(st.safety[2], st.align_self.name()),
        "justify-self" => safely(st.safety[5], st.justify_self.name()),
        "row-gap" | "grid-row-gap" => size(st.gap.0, "normal"),
        "column-gap" | "grid-column-gap" => size(st.gap.1, "normal"),
        "column-count" => st.columns.0.map_or("auto".to_string(), |n| n.to_string()),
        "column-width" => st.columns.1.map_or("auto".to_string(), px),
        "column-rule-width" => px(st.column_rule.0),
        "column-rule-style" => st.column_rule.1.name().to_string(),
        "column-rule-color" => color(st.column_rule.2.unwrap_or(st.color)),
        "column-span" => if st.column_span { "all" } else { "none" }.to_string(),
        "break-inside" => st.breaks[0].name().to_string(),
        "break-before" => st.breaks[1].name().to_string(),
        "break-after" => st.breaks[2].name().to_string(),
        // The old names know only the old words.
        "page-break-inside" | "page-break-before" | "page-break-after" => match st.breaks[["inside", "before", "after"].iter().position(|w| prop.ends_with(w))?] {
            Break::Page => "always",
            b @ (Break::Avoid | Break::Left | Break::Right) => b.name(),
            _ => "auto",
        }
        .to_string(),
        "grid-template-columns" => tracks(&st.grid_columns),
        "grid-template-rows" => tracks(&st.grid_rows),
        "grid-auto-columns" => st.grid_auto[0].iter().map(track).collect::<Vec<_>>().join(" "),
        "grid-auto-rows" => st.grid_auto[1].iter().map(track).collect::<Vec<_>>().join(" "),
        // Grid 1, 8.5: "row" goes without saying beside "dense".
        "grid-auto-flow" => match st.grid_flow {
            (false, false) => "row",
            (false, true) => "dense",
            (true, false) => "column",
            (true, true) => "column dense",
        }
        .to_string(),
        "grid-column-start" => line(&st.grid_place[0]),
        "grid-column-end" => line(&st.grid_place[1]),
        "grid-row-start" => line(&st.grid_place[2]),
        "grid-row-end" => line(&st.grid_place[3]),
        "grid-template-areas" => match &st.grid_areas {
            None => "none".to_string(),
            Some(a) => (0..a.rows).map(|r| {
                let name = |c| a.list.iter().find(|(_, b)| (b[0]..b[1]).contains(&c) && (b[2]..b[3]).contains(&r)).map_or(".", |(n, _)| n);
                quoted(&(0..a.cols).map(name).collect::<Vec<_>>().join(" "))
            }).collect::<Vec<_>>().join(" "),
        },
        "object-fit" => st.object_fit.name().to_string(),
        "aspect-ratio" => Some(st.word(css::Prop::RatioOf)).filter(|w| !w.is_empty()).unwrap_or("auto").to_string(),
        "appearance" | "-webkit-appearance" => if st.bare { "none" } else { "auto" }.to_string(),
        "text-overflow" => if st.text_ellipsis { "ellipsis" } else { "clip" }.to_string(),
        "text-decoration-line" => decoration_lines(st.text_decoration),
        "outline-width" => px(st.outline.0),
        "outline-style" => st.outline.1.name().to_string(),
        "outline-color" => color(st.outline.2.unwrap_or(st.color)),
        "outline-offset" => px(st.outline.3),
        "list-style-type" => match st.word(css::Prop::ListMark) {
            "" => st.list_style_type.name().to_string(),
            m => m.strip_prefix('"').map_or_else(|| ident(m), quoted),
        },
        "counter-reset" | "counter-increment" | "counter-set" => {
            let which = ["counter-reset", "counter-increment", "counter-set"].iter().position(|n| *n == prop).unwrap_or(0);
            match &st.counters[which] {
                None => "none".to_string(),
                Some(l) => l.iter().map(|(n, v)| format!("{n} {v}")).collect::<Vec<_>>().join(" "),
            }
        }
        "quotes" => match &st.quotes {
            None => "auto".to_string(),
            Some(q) if q.is_empty() => "none".to_string(),
            Some(q) => q.iter().map(|(a, b)| format!("{} {}", quoted(a), quoted(b))).collect::<Vec<_>>().join(" "),
        },
        "list-style-position" => if st.list_style_inside { "inside" } else { "outside" }.to_string(),
        "content" => match &st.content {
            None => "normal".to_string(),
            Some(items) if items.is_empty() => quoted(""),
            Some(items) => items.iter().map(|i| match i {
                css::ContentItem::Str(s) => quoted(s),
                css::ContentItem::Attr(a) => format!("attr({a})"),
                css::ContentItem::Counter(n, t) if *t == css::ListType::Decimal => format!("counter({n})"),
                css::ContentItem::Counter(n, t) => format!("counter({n}, {})", t.name()),
                css::ContentItem::Counters(n, s, t) if *t == css::ListType::Decimal => format!("counters({n}, {})", quoted(s)),
                css::ContentItem::Counters(n, s, t) => format!("counters({n}, {}, {})", quoted(s), t.name()),
                css::ContentItem::Quote(open, shown) => format!("{}{}-quote", if *shown { "" } else { "no-" }, if *open { "open" } else { "close" }),
                css::ContentItem::Image(u) => format!("url({})", quoted(u)),
            }).collect::<Vec<_>>().join(" "),
        },
        "-webkit-line-clamp" | "line-clamp" => st.line_clamp.map_or("none".to_string(), |n| n.to_string()),
        "fill" => color(st.fill),
        "stroke" => if st.stroke.a == 0 { "none".to_string() } else { color(st.stroke) },
        "stroke-width" => px(st.stroke_width),
        // Text always runs from left to right and lines from top to bottom.
        "direction" => if st.rtl { "rtl" } else { "ltr" }.to_string(),
        "writing-mode" => "horizontal-tb".to_string(),
        p if p.starts_with("border-") && p.ends_with("-radius") => match st.corner(CORNERS.iter().position(|c| p.contains(c))?) {
            (x, y) if x == y => size(x, "0px"),
            (x, y) => format!("{} {}", size(x, "0px"), size(y, "0px")),
        },
        "font-size" => px(st.font_size),
        "font-weight" => st.font_weight.to_string(),
        "font-style" => st.look.style_written(st.italic),
        "font-stretch" => format!("{}%", st.look.width()),
        "font-variation-settings" => crate::look::places_written(&st.look.places),
        "font-size-adjust" => crate::look::adjust_written(st.look.adjust),
        "font-palette" => st.look.palette.written(),
        "font-variant-alternates" => crate::look::alternates_written(st.look.sets[6], &st.look.names),
        "font-family" => list(&st.font_family, |f| family(f)),
        "line-height" => match st.line_height {
            LineH::Normal => "normal".to_string(),
            LineH::Number(n) => px(n * st.font_size),
            LineH::Px(v) => px(v),
        },
        "width" => size(st.width, "auto"),
        "height" => size(st.height, "auto"),
        "min-width" => size(st.min_width, "0px"),
        "min-height" => size(st.min_height, "0px"),
        "max-width" => size(st.max_width, "none"),
        "max-height" => size(st.max_height, "none"),
        "top" | "right" | "bottom" | "left" => size(st.offset[side(prop)?], "auto"),
        "opacity" => num(st.opacity),
        "text-indent" => size(st.text_indent, "0px"),
        "letter-spacing" => if st.letter_spacing == 0.0 { "normal".to_string() } else { px(st.letter_spacing) },
        "word-spacing" => px(st.word_spacing),
        "font-feature-settings" => crate::look::settings_written(&st.look.settings),
        p if p.starts_with("font-") && crate::look::SETS.iter().any(|s| s.0 == p) => {
            let i = crate::look::SETS.iter().position(|s| s.0 == p)?;
            crate::look::written(i, st.look.sets[i])
        }
        "text-shadow" if st.text_shadow.is_empty() => "none".to_string(),
        "text-shadow" => list(&st.text_shadow, |(s, own)| format!("{} {} {} {}", color(if *own { st.color } else { s.color }), px(s.x), px(s.y), px(s.blur))),
        "border-collapse" => if st.border_collapse { "collapse" } else { "separate" }.to_string(),
        "border-spacing" if st.border_spacing.0 == st.border_spacing.1 => px(st.border_spacing.0),
        "border-spacing" => format!("{} {}", px(st.border_spacing.0), px(st.border_spacing.1)),
        "caption-side" => if st.caption_below { "bottom" } else { "top" }.to_string(),
        "table-layout" => if st.table_fixed { "fixed" } else { "auto" }.to_string(),
        "empty-cells" => if st.empty_hide { "hide" } else { "show" }.to_string(),
        "box-sizing" => if st.border_box { "border-box" } else { "content-box" }.to_string(),
        "vertical-align" => match st.vertical_align {
            VAlignC::Px(v) => px(v),
            VAlignC::Pct(p) => format!("{p}%"),
            other => kebab(format!("{other:?}")),
        },
        p if p.starts_with("margin-") => size(st.margin[side(p)?], "auto"),
        p if p.starts_with("padding-") => size(st.padding[side(p)?], "0px"),
        p if p.starts_with("border-") && p.ends_with("-width") => px(st.bw(side(p)?)),
        p if p.starts_with("border-") && p.ends_with("-style") => st.border_style[side(p)?].name().to_string(),
        p if p.starts_with("border-") && p.ends_with("-color") => color(st.bc(side(p)?)),
        _ => return crate::rare::computed(st, prop),
    })
}

#[cfg(test)]
mod tests {
    use crate::font::Fonts;
    use crate::net::Net;
    use crate::page::Page;
    use std::cell::RefCell;

    thread_local! {
        /// The page each test asks, made when it first does.
        static ASKED: RefCell<Option<(Net, Fonts, Page)>> = const { RefCell::new(None) };
    }

    /// What getComputedStyle says of some properties of an element styled so. `outer` styles what it is in.
    fn told_in(outer: &str, css: &str, props: &[&str]) -> Vec<String> {
        ASKED.with_borrow_mut(|asked| {
            let (net, fonts, page) = asked.get_or_insert_with(|| {
                let (mut net, mut fonts) = (Net::default(), Fonts::new());
                let url = url::Url::parse("http://site.example/").unwrap();
                let page = Page::build(&url, "<!DOCTYPE html><style></style><body><div id=o><div id=t title=x></div></div><script></script>", &mut net, &mut fonts, 800.0, 600.0, true);
                (net, fonts, page)
            });
            let sheet = format!("#o {{ {outer} }} #t {{ {css} }} #t::before {{ {css} }}");
            let said = props.iter().map(|prop| {
                let (prop, pseudo) = prop.strip_prefix("::before ").map_or((*prop, "null"), |p| (p, "'::before'"));
                format!("getComputedStyle(document.getElementById('t'), {pseudo}).getPropertyValue('{prop}')")
            });
            let code = format!("document.querySelector('style').textContent = {sheet:?}; document.title = [{}].join('\\n')", said.collect::<Vec<_>>().join(", "));
            page.evaluate(net, fonts, &code).unwrap();
            let title = page.dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| page.dom.element(n).is_some_and(|e| e.tag == "title")).unwrap();
            let text = page.dom.text_content(title);
            text.split('\n').map(str::to_string).collect()
        })
    }

    fn told(css: &str, props: &[&str]) -> Vec<String> {
        told_in("", css, props)
    }

    fn one(css: &str, prop: &str) -> String {
        told(css, &[prop]).remove(0)
    }

    #[test]
    fn colours_are_told_in_rgb_with_no_more_of_the_alpha_than_is_needed() {
        assert_eq!(told("color: #0a141e; background-color: rgba(10, 20, 30, 0.5)", &["color", "background-color"]), ["rgb(10, 20, 30)", "rgba(10, 20, 30, 0.5)"]);
        assert_eq!(one("color: rgb(0 0 0 / 0.2)", "color"), "rgba(0, 0, 0, 0.2)");
        assert_eq!(one("color: #00000054", "color"), "rgba(0, 0, 0, 0.33)");
        assert_eq!(one("color: #00000001", "color"), "rgba(0, 0, 0, 0.004)", "a third digit where two would name another amount");
        assert_eq!(one("color: transparent", "color"), "rgba(0, 0, 0, 0)");
    }

    #[test]
    fn gradients_are_told_as_briefly_as_they_can_be() {
        let image = |css: &str| one(&format!("background-image: {css}"), "background-image");
        let (red, blue) = ("rgb(255, 0, 0)", "rgb(0, 0, 255)");
        assert_eq!(image("none"), "none");
        assert_eq!(image("linear-gradient(red, blue)"), format!("linear-gradient({red}, {blue})"));
        assert_eq!(image("linear-gradient(to bottom, red, blue)"), format!("linear-gradient({red}, {blue})"), "downwards goes without saying");
        assert_eq!(image("linear-gradient(180deg, red, blue)"), format!("linear-gradient({red}, {blue})"));
        assert_eq!(image("linear-gradient(to right, red 10%, blue 30px)"), format!("linear-gradient(to right, {red} 10%, {blue} 30px)"));
        assert_eq!(image("linear-gradient(to top, red, blue)"), format!("linear-gradient(to top, {red}, {blue})"));
        assert_eq!(image("linear-gradient(45deg, red, blue)"), format!("linear-gradient(45deg, {red}, {blue})"));
        assert_eq!(image("repeating-linear-gradient(red, blue 20px)"), format!("repeating-linear-gradient({red}, {blue} 20px)"));
        assert_eq!(image("radial-gradient(red, blue)"), format!("radial-gradient({red}, {blue})"));
        assert_eq!(image("radial-gradient(circle, red, blue)"), format!("radial-gradient(circle, {red}, {blue})"));
        assert_eq!(image("radial-gradient(closest-side at 10px 20px, red, blue)"), format!("radial-gradient(closest-side at 10px 20px, {red}, {blue})"));
        assert_eq!(image("radial-gradient(circle farthest-side, red, blue)"), format!("radial-gradient(circle farthest-side, {red}, {blue})"));
        assert_eq!(image("radial-gradient(closest-corner, red, blue)"), format!("radial-gradient(closest-corner, {red}, {blue})"));
        assert_eq!(image("radial-gradient(circle 50px, red, blue)"), format!("radial-gradient(50px, {red}, {blue})"), "one length can only be a circle");
        assert_eq!(image("radial-gradient(10px 20px at 25% 75%, red, blue)"), format!("radial-gradient(10px 20px at 25% 75%, {red}, {blue})"));
        assert_eq!(image("repeating-radial-gradient(red, blue 20px)"), format!("repeating-radial-gradient({red}, {blue} 20px)"));
        assert_eq!(image("conic-gradient(red, blue)"), format!("conic-gradient({red}, {blue})"));
        assert_eq!(image("conic-gradient(from 90deg, red, blue)"), format!("conic-gradient(from 90deg, {red}, {blue})"));
        assert_eq!(image("conic-gradient(from 90deg at 10px 20px, red, blue)"), format!("conic-gradient(from 90deg at 10px 20px, {red}, {blue})"));
        assert_eq!(image("conic-gradient(at 25% 75%, red 90deg, blue)"), format!("conic-gradient(at 25% 75%, {red} 90deg, {blue})"));
        // Several pictures, one over another.
        assert_eq!(image("url(a.png), none, linear-gradient(red, blue)"), format!("url(\"http://site.example/a.png\"), none, linear-gradient({red}, {blue})"));
    }

    #[test]
    fn backgrounds_are_told_layer_by_layer() {
        let css = "background: url(a.png) 10px 20px / cover no-repeat fixed content-box padding-box, linear-gradient(red, blue) right bottom / 10px 20px repeat-x";
        assert_eq!(
            told(css, &["background-repeat", "background-position", "background-position-x", "background-position-y", "background-size", "background-origin", "background-clip", "background-attachment"]),
            ["no-repeat, repeat-x", "10px 20px, 100% 100%", "10px, 100%", "20px, 100%", "cover, 10px 20px", "content-box, padding-box", "padding-box, border-box", "fixed, scroll"]
        );
        assert_eq!(told("background-size: contain, auto, 30px, 40% auto, auto 50px", &["background-size"]), ["contain, auto, 30px auto, 40% auto, auto 50px"]);
        assert_eq!(told("background-position: center; -webkit-background-clip: text", &["background-position", "-webkit-background-clip", "background-attachment"]), ["50% 50%", "text", "scroll"]);
        assert_eq!(one("", "background-image"), "none");
    }

    #[test]
    fn filters_are_told_by_their_kind_and_amount() {
        let filter = |css: &str| one(&format!("color: rgb(1, 2, 3); filter: {css}"), "filter");
        assert_eq!(filter("none"), "none");
        assert_eq!(filter("blur(2px)"), "blur(2px)");
        assert_eq!(filter("opacity(0.5)"), "opacity(0.5)");
        assert_eq!(filter("drop-shadow(1px 2px 3px red)"), "drop-shadow(rgb(255, 0, 0) 1px 2px 3px)");
        assert_eq!(filter("drop-shadow(1px 2px)"), "drop-shadow(rgb(1, 2, 3) 1px 2px 0px)", "in the colour of the text");
        assert_eq!(filter("brightness(1.5)"), "brightness(1.5)");
        assert_eq!(filter("contrast(2)"), "contrast(2)");
        assert_eq!(filter("invert(1)"), "invert(1)");
        assert_eq!(filter("grayscale(1)"), "grayscale(1)");
        assert_eq!(filter("blur(1px) brightness(2) opacity(0.25)"), "blur(1px) brightness(2) opacity(0.25)");
        assert_eq!(told("backdrop-filter: blur(4px); -webkit-filter: blur(1px)", &["backdrop-filter", "-webkit-backdrop-filter", "-webkit-filter"]), ["blur(4px)", "blur(4px)", "blur(1px)"]);
    }

    #[test]
    fn the_single_transforms_and_the_blending_are_told() {
        assert_eq!(told("", &["translate", "rotate", "scale", "mix-blend-mode", "transform"]), ["none", "none", "none", "normal", "none"]);
        assert_eq!(told("translate: 10px; rotate: 45deg; scale: 2", &["translate", "rotate", "scale"]), ["10px", "45deg", "2"]);
        assert_eq!(told("translate: 10px 20px; rotate: 0.25turn; scale: 2 3", &["translate", "rotate", "scale"]), ["10px 20px", "90deg", "2 3"]);
        assert_eq!(told("translate: 50% 20px", &["translate"]), ["50% 20px"]);
        for mode in ["multiply", "color-dodge", "color-burn", "hard-light", "soft-light", "plus-lighter"] {
            assert_eq!(one(&format!("mix-blend-mode: {mode}"), "mix-blend-mode"), mode);
        }
    }

    #[test]
    fn transitions_and_animations_are_told_as_lists() {
        assert_eq!(
            told("transition: opacity 2s 1s, all 0.5s, margin-left 250ms", &["transition-property", "transition-duration", "transition-delay"]),
            ["opacity, all, margin-left", "2s, 0.5s, 0.25s", "1s, 0s, 0s"]
        );
        assert_eq!(one("transition-property: none", "transition-property"), "none");
        assert_eq!(
            told("animation: spin 3s 500ms infinite paused, none, fade 1s 2.5", &["animation-name", "animation-duration", "animation-delay", "animation-iteration-count", "animation-play-state"]),
            ["spin, none, fade", "3s, 0s, 1s", "0.5s, 0s, 0s", "infinite, 1, 2.5", "paused, running, running"]
        );
    }

    #[test]
    fn a_grid_tells_its_tracks_as_written_until_it_is_laid_out() {
        // One that is not shown has no tracks of any size, so says what its style says.
        let columns = |css: &str| one(&format!("display: none; {css}"), "grid-template-columns");
        assert_eq!(columns("display: grid"), "none");
        assert_eq!(columns("grid-template-columns: 100px 1fr minmax(10px, 2fr) fit-content(50px) min-content max-content auto 25%"), "100px 1fr minmax(10px, 2fr) fit-content(50px) min-content max-content auto 25%");
        assert_eq!(columns("grid-template-columns: repeat(auto-fill, 100px)"), "repeat(auto-fill, 100px)");
        assert_eq!(columns("grid-template-columns: 10px repeat(auto-fit, minmax(50px, 1fr)) 20px"), "10px repeat(auto-fit, minmax(50px, 1fr)) 20px");
        assert_eq!(columns("grid-template-columns: repeat(2, 10px 1fr)"), "repeat(2, 10px 1fr)");
        // One that is shown says how wide each track came out.
        assert_eq!(
            told_in("width: 400px", "display: grid; grid-template-columns: 100px 1fr 2fr; grid-template-rows: 30px 20px", &["grid-template-columns", "grid-template-rows"]),
            ["100px 100px 200px", "30px 20px"]
        );
        // Where an element is put on the grid of what it is in.
        assert_eq!(told("", &["grid-column-start", "grid-row-end", "grid-column", "grid-area"]), ["auto", "auto", "auto", "auto"]);
        assert_eq!(
            told("grid-column: 2 / span 3; grid-row: a / span 2 b", &["grid-column-start", "grid-column-end", "grid-row-start", "grid-row-end", "grid-column", "grid-row", "grid-area"]),
            ["2", "span 3", "a", "span 2 b", "2 / span 3", "a / span 2 b", "a / 2 / span 2 b / span 3"]
        );
        assert_eq!(told("grid-column: 2 line; grid-row: -1", &["grid-column", "grid-row"]), ["2 line", "-1"]);
        assert_eq!(told("grid-template-areas: 'head head' 'side .'", &["grid-template-areas"]), ["\"head head\" \"side .\""]);
        assert_eq!(told("align-self: center; justify-self: stretch; align-items: flex-end", &["align-self", "justify-self", "align-items"]), ["center", "stretch", "flex-end"]);
        assert_eq!(told("", &["align-self", "justify-self"]), ["auto", "auto"]);
    }

    #[test]
    fn lengths_are_told_in_pixels_once_they_are_known() {
        // Of something that is not shown only its style can be told.
        assert_eq!(
            told("display: none; width: calc(50% + 10px); height: 40%; max-width: 100px; min-height: 5em; top: 2px; left: auto; margin-left: auto; padding-top: 10%", &["width", "height", "max-width", "max-height", "min-width", "min-height", "top", "left", "margin-left", "padding-top"]),
            ["calc(50% + 10px)", "40%", "100px", "none", "0px", "80px", "2px", "auto", "auto", "10%"]
        );
        // Of something that is shown, what it came to.
        assert_eq!(
            told_in("width: 400px; height: 300px", "width: calc(50% + 10px); height: 40%; margin-left: auto; padding-top: 10%; box-sizing: border-box", &["width", "height", "margin-left", "padding-top", "margin", "padding", "box-sizing"]),
            ["210px", "120px", "190px", "40px", "0px 0px 0px 190px", "40px 0px 0px", "border-box"]
        );
        assert_eq!(told("font-size: 20px; line-height: 1.5; letter-spacing: 2px; word-spacing: 3px; text-indent: 1em", &["line-height", "letter-spacing", "word-spacing", "text-indent"]), ["30px", "2px", "3px", "20px"]);
        assert_eq!(told("line-height: 18px", &["line-height", "letter-spacing", "word-spacing", "text-indent"]), ["18px", "normal", "0px", "0px"]);
        assert_eq!(one("", "line-height"), "normal");
        assert_eq!(told("width: 10.5px; opacity: 0.25; z-index: 5", &["width", "opacity", "z-index"]), ["10.5px", "0.25", "5"]);
        assert_eq!(told("", &["opacity", "z-index", "pointer-events", "visibility"]), ["1", "auto", "auto", "visible"]);
    }

    #[test]
    fn tables_lists_and_made_up_content_are_told() {
        assert_eq!(
            told("border-collapse: collapse; border-spacing: 2px 4px; caption-side: bottom; table-layout: fixed; empty-cells: hide", &["border-collapse", "border-spacing", "caption-side", "table-layout", "empty-cells"]),
            ["collapse", "2px 4px", "bottom", "fixed", "hide"]
        );
        assert_eq!(told("", &["border-collapse", "caption-side", "table-layout", "empty-cells", "box-sizing", "list-style-position"]), ["separate", "top", "auto", "show", "content-box", "outside"]);
        assert_eq!(told("vertical-align: 5px", &["vertical-align"]), ["5px"]);
        assert_eq!(told("vertical-align: 50%", &["vertical-align"]), ["50%"]);
        assert_eq!(told("vertical-align: text-top; list-style-position: inside; pointer-events: none", &["vertical-align", "list-style-position", "pointer-events"]), ["text-top", "inside", "none"]);
        assert_eq!(one("", "vertical-align"), "baseline");
        assert_eq!(one("", "quotes"), "auto");
        assert_eq!(one("quotes: none", "quotes"), "none");
        assert_eq!(one("quotes: '\u{ab}' '\u{bb}' '\"' '\"'", "quotes"), "\"\u{ab}\" \"\u{bb}\" \"\\\"\" \"\\\"\"");
        assert_eq!(one("", "content"), "normal");
        assert_eq!(
            one("content: 'a' attr(title) counter(c) counter(c, upper-roman) counters(c, '.') counters(c, '.', lower-alpha) open-quote close-quote no-open-quote no-close-quote", "::before content"),
            "\"a\" attr(title) counter(c) counter(c, upper-roman) counters(c, \".\") counters(c, \".\", lower-alpha) open-quote close-quote no-open-quote no-close-quote"
        );
        assert_eq!(one("content: ''", "::before content"), "\"\"");
    }

    #[test]
    fn properties_of_the_pages_own_are_told_as_they_were_written() {
        assert_eq!(one("--x:  a(1, \"q\") [b] (c) #d 10% 5px ", "--x"), "a(1, \"q\") [b] (c) #d 10% 5px");
        assert_eq!(one("--x: url(a.png) @media 'it\\'s'", "--x"), "url(\"a.png\") @media \"it's\"");
        assert_eq!(one("", "--none"), "");
    }

    #[test]
    fn the_end_is_not_the_end_of_the_flex_line() {
        assert_eq!(told("justify-self: end; align-self: end", &["justify-self", "align-self"]), ["end", "end"]);
        assert_eq!(told("justify-self: start; align-self: flex-end", &["justify-self", "align-self"]), ["start", "flex-end"]);
        assert_eq!(told("justify-self: flex-start; align-self: start", &["justify-self", "align-self"]), ["flex-start", "start"]);
    }

    #[test]
    #[ignore = "a custom property whose value is a block in braces comes out empty; CSS Syntax takes everything up to the next semicolon outside any block as the value, braces and all"]
    fn a_property_of_the_pages_own_may_be_a_block() {
        assert_eq!(one("--x: {a: b; c}", "--x"), "{a: b; c}");
    }

    #[test]
    fn inherit_takes_the_value_of_the_box_outside() {
        // CSS Cascade 4, 7.3.2: `inherit` gives a property the computed value it has on the parent,
        // whether or not the property is one that is inherited of itself.
        let given = [
            ("display", "list-item"), ("position", "relative"), ("float", "right"), ("clear", "both"), ("width", "123px"), ("height", "45px"),
            ("border-top-width", "3px"), ("border-right-width", "4px"), ("border-bottom-width", "5px"), ("border-left-width", "6px"),
            ("border-top-style", "dashed"), ("border-right-style", "dotted"), ("border-bottom-style", "double"), ("border-left-style", "groove"),
            ("border-top-color", "rgb(1, 2, 3)"), ("border-right-color", "rgb(2, 3, 4)"), ("border-bottom-color", "rgb(3, 4, 5)"), ("border-left-color", "rgb(4, 5, 6)"),
            ("top", "7px"), ("right", "8px"), ("bottom", "9px"), ("left", "10px"),
            ("background-color", "rgb(9, 8, 7)"), ("background-image", "linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255))"), ("background-size", "10px 20px"), ("background-clip", "content-box"),
            ("background-origin", "content-box"), ("background-repeat", "no-repeat"), ("background-position", "10px 20px"), ("background-attachment", "fixed"),
            ("transform", "matrix(1, 0, 0, 1, 10, 20)"), ("transform-origin", "10px 20px"), ("rotate", "45deg"), ("scale", "2"), ("translate", "10px 20px"),
            ("filter", "blur(2px)"), ("backdrop-filter", "blur(3px)"), ("mix-blend-mode", "multiply"), ("box-shadow", "rgb(255, 0, 0) 1px 2px 3px 0px"),
            ("box-sizing", "border-box"), ("opacity", "0.5"), ("z-index", "7"), ("overflow", "hidden"), ("vertical-align", "top"), ("text-decoration-line", "underline"),
            ("text-overflow", "ellipsis"), ("object-fit", "cover"), ("aspect-ratio", "2 / 1"),  
            ("column-count", "3"), ("column-width", "80px"), ("column-rule-width", "2px"), ("column-rule-style", "solid"), ("column-rule-color", "rgb(5, 6, 7)"), ("column-span", "all"),
            ("break-inside", "avoid"), ("break-before", "column"), ("break-after", "column"),
            ("outline-width", "2px"), ("outline-style", "dotted"), ("outline-color", "rgb(6, 7, 8)"), ("outline-offset", "3px"),
            ("counter-reset", "a 1"), ("counter-increment", "b 2"), ("counter-set", "c 3"), ("table-layout", "fixed"),
            ("flex-direction", "column"), ("flex-wrap", "wrap"), ("justify-content", "center"), ("align-content", "center"), ("align-items", "center"), ("align-self", "center"),
            ("justify-items", "center"), ("justify-self", "center"), ("flex-grow", "2"), ("flex-shrink", "3"), ("flex-basis", "40px"), ("order", "4"), ("row-gap", "5px"), ("column-gap", "6px"),
            ("grid-template-columns", "10px 20px"), ("grid-template-rows", "30px"), ("grid-column-start", "2"), ("grid-column-end", "3"), ("grid-row-start", "4"), ("grid-row-end", "5"),
            ("grid-auto-flow", "column"), ("grid-template-areas", "\"a b\""), ("grid-auto-columns", "11px"), ("grid-auto-rows", "12px"),
            ("border-top-left-radius", "1px"), ("border-top-right-radius", "2px"), ("border-bottom-right-radius", "3px"), ("border-bottom-left-radius", "4px"),
            ("transition-property", "opacity"), ("transition-duration", "2s"), ("transition-delay", "1s"),
            ("animation-name", "spin"), ("animation-duration", "3s"), ("animation-delay", "2s"), ("animation-iteration-count", "4"),
            ("animation-play-state", "paused"),
            // And those that are inherited anyway, when asked outright.
            ("color", "rgb(10, 20, 30)"), ("font-family", "monospace"), ("font-size", "31px"), ("font-weight", "700"), ("font-style", "italic"), ("line-height", "37px"),
            ("text-align", "center"), ("text-indent", "12px"), ("text-transform", "uppercase"), ("white-space", "pre"), ("word-break", "break-all"), ("overflow-wrap", "anywhere"), ("visibility", "hidden"), ("pointer-events", "none"),
            ("cursor", "pointer"), ("color-scheme", "light dark"), ("list-style-type", "square"), ("list-style-position", "inside"), ("quotes", "\"<\" \">\""), ("border-collapse", "collapse"),
            ("border-spacing", "3px 4px"), ("caption-side", "bottom"), ("empty-cells", "hide"), ("letter-spacing", "2px"), ("word-spacing", "3px"), ("text-shadow", "rgb(255, 0, 0) 1px 2px 3px"),
            ("font-variant-ligatures", "no-common-ligatures contextual"), ("font-variant-caps", "small-caps"), ("font-variant-numeric", "oldstyle-nums tabular-nums"), ("font-variant-east-asian", "ruby"),
            ("font-variant-position", "sub"), ("font-variant-emoji", "text"), ("font-variant-alternates", "historical-forms"), ("font-kerning", "none"), ("font-feature-settings", "\"cv02\" 3, \"ss01\""),
            ("fill", "rgb(1, 1, 1)"), ("stroke", "rgb(2, 2, 2)"), ("stroke-width", "3px"),
        ];
        let props: Vec<&str> = given.iter().map(|g| g.0).collect();
        let plain = told("", &props);
        // The parent is given every value at once; borders and outlines need a style to have a width, and offsets a position.
        let outer: String = given.iter().map(|(p, v)| format!("{p}: {v}; ")).collect();
        let inherits: String = given.iter().map(|(p, _)| format!("{p}: inherit; ")).collect();
        let got = told_in(&outer, &inherits, &props);
        let mut wrong = Vec::new();
        for (k, (prop, value)) in given.iter().enumerate() {
            if got[k] != *value {
                wrong.push(format!("{prop}: {:?}, not {value:?} (by itself {:?})", got[k], plain[k]));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
