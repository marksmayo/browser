//! Styles as scripts see them: what `getComputedStyle` says of each property.

use crate::css::{self, Color, Display, GradientKind, Len, Reach, Tok};
use crate::effects::{BgImage, BgSize, Blend, Effects, Filter};
use crate::gridcss::{Bound, GridLine, Template, Track};
use crate::style::{LineH, Size, Style, VAlignC};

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

fn px(v: f32) -> String {
    if v == v.round() { format!("{}px", v as i64) } else { format!("{}px", (v * 1000.0).round() / 1000.0) }
}

fn size(s: Size, auto: &str) -> String {
    match s {
        Size::Auto => auto.to_string(),
        Size::Px(v) => px(v),
        Size::Pct(p) => format!("{p}%"),
        Size::Calc(v, p) => format!("calc({p}% + {})", px(v)),
    }
}

fn color(c: Color) -> String {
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
    pub tracks: Option<[Vec<f32>; 2]>,
}

/// One value for each side, as short as it can be said.
fn sides(v: [String; 4]) -> String {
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
        Len::Calc(_) | Len::Auto => "auto".to_string(),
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
        Filter::Opacity(o) => format!("opacity({o})"),
        Filter::Shadow(x, y, blur, c) => format!("drop-shadow({} {} {} {})", color(c.unwrap_or(text)), px(*x), px(*y), px(*blur)),
        // Only the matrix is kept, so its amount is told and its kind guessed from its shape.
        Filter::Colors(m) if m[0][1] == 0.0 && m[0][3] == 0.0 => format!("brightness({})", m[0][0]),
        Filter::Colors(m) if m[0][1] == 0.0 && m[0][0] > 0.0 => format!("contrast({})", m[0][0]),
        Filter::Colors(m) if m[0][1] == 0.0 => format!("invert({})", m[0][3]),
        Filter::Colors(_) => "grayscale(1)".to_string(),
    };
    list.iter().map(one).collect::<Vec<_>>().join(" ")
}

fn tracks(t: &Template<Size>, used: Option<&[f32]>) -> String {
    if let Some(sizes) = used.filter(|s| !s.is_empty()) {
        // Grid 1, 7.2.6: the tracks as they came out, with the names of the lines between them.
        let named = |i: usize| {
            let here: Vec<&str> = t.names.iter().filter(|(_, at)| *at == i).map(|(n, _)| &**n).collect();
            (!here.is_empty() && t.repeat.is_none()).then(|| format!("[{}]", here.join(" ")))
        };
        let mut out: Vec<String> = Vec::new();
        for (i, v) in sizes.iter().enumerate() {
            out.extend(named(i));
            out.push(px(*v));
        }
        out.extend(named(sizes.len()));
        return out.join(" ");
    }
    if t.tracks.is_empty() && t.repeat.is_none() {
        return "none".to_string();
    }
    let all = |l: &[Track<Size>]| l.iter().map(track).collect::<Vec<_>>();
    let mut out = all(&t.tracks);
    if let Some(r) = &t.repeat {
        out.insert(r.at.min(out.len()), format!("repeat({}, {})", if r.fit { "auto-fit" } else { "auto-fill" }, all(&r.tracks).join(" ")));
    }
    out.join(" ")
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

fn line(l: &GridLine) -> String {
    match l {
        GridLine::Auto => "auto".to_string(),
        GridLine::Line(n) => n.to_string(),
        GridLine::Span(n) => format!("span {n}"),
        GridLine::Named(name, n) => format!("{n} {name}"),
        // The shortest way of saying it: a span of one is not written.
        GridLine::Until(name, 1) => format!("span {name}"),
        GridLine::Until(name, n) => format!("span {n} {name}"),
        GridLine::Area(name) => name.to_string(),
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

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-right", "bottom-left"];

/// Serialise one property of a computed style, as getComputedStyle reports it. `used` asks for a
/// layout: only for values that cannot be told without one.
pub fn value(st: &Style, prop: &str, used: &mut dyn FnMut() -> Option<Used>) -> Option<String> {
    if prop.starts_with("--") {
        return st.vars.get(prop).or_else(|| st.local_vars.get(prop)).map(|v| text(v).trim().to_string());
    }
    let shown = !matches!(st.display, Display::None | Display::Contents);
    match prop {
        "width" | "height" if shown => {
            if let Some((w, h)) = used().and_then(|u| u.size) {
                return Some(px(if prop == "width" { w } else { h }));
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            let i = side(prop)?;
            let own = if prop.starts_with('m') { st.margin[i] } else { st.padding[i] };
            if let (false, true, Some(u)) = (matches!(own, Size::Px(_)), shown, if shown && !matches!(own, Size::Px(_)) { used() } else { None }) {
                return Some(px(if prop.starts_with('m') { u.margin[i] } else { u.padding[i] }));
            }
        }
        "grid-template-columns" | "grid-template-rows" if matches!(st.display, Display::Grid | Display::InlineGrid) => {
            let i = usize::from(prop.ends_with("rows"));
            let own = [&st.grid_columns, &st.grid_rows][i];
            let u = used().and_then(|u| u.tracks);
            return Some(tracks(own, u.as_ref().map(|t| &t[i][..])));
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
        "border-radius" => return Some(sides(CORNERS.map(|c| part(&format!("border-{c}-radius"))))),
        "inset" => return Some(sides(["top", "right", "bottom", "left"].map(&mut part))),
        "outline" => return Some(["outline-width", "outline-style", "outline-color"].map(&mut part).join(" ")),
        "column-rule" => return Some(["column-rule-width", "column-rule-style", "column-rule-color"].map(&mut part).join(" ")),
        "columns" => return Some(format!("{} {}", part("column-width"), part("column-count")).replace("auto auto", "auto").replace("auto ", "").replace(" auto", "")),
        "flex" => return Some(["flex-grow", "flex-shrink", "flex-basis"].map(&mut part).join(" ")),
        "flex-flow" => return Some(["flex-direction", "flex-wrap"].map(&mut part).join(" ")),
        "gap" | "grid-gap" => {
            let (a, b) = (part("row-gap"), part("column-gap"));
            return Some(if a == b { a } else { format!("{a} {b}") });
        }
        "grid-column" | "grid-row" => return Some(lines(&["start", "end"].map(|k| part(&format!("{prop}-{k}"))))),
        "grid-area" => return Some(lines(&["grid-row-start", "grid-column-start", "grid-row-end", "grid-column-end"].map(&mut part))),
        // Grid 1, 7.4: the rows, each after the areas it holds where areas are named, then the columns.
        "grid-template" => {
            let (rows, columns) = (part("grid-template-rows"), part("grid-template-columns"));
            let sizes: Vec<&str> = rows.split(' ').collect();
            let after = |s: String| if columns == "none" { s } else { format!("{s} / {columns}") };
            return Some(match &st.grid_areas {
                Some(_) if rows == "none" => after(part("grid-template-areas")),
                Some(a) if sizes.len() == a.rows && !rows.contains(['[', '(']) => {
                    let areas = part("grid-template-areas");
                    let strings: Vec<&str> = areas.split("\" \"").collect();
                    after(strings.iter().zip(&sizes).enumerate().map(|(i, (s, size))| format!("{}{s}{} {size}", if i == 0 { "" } else { "\"" }, if i + 1 == strings.len() { "" } else { "\"" })).collect::<Vec<_>>().join(" "))
                }
                _ if rows == "none" && columns == "none" => "none".to_string(),
                _ => format!("{rows} / {columns}"),
            });
        }
        "list-style" => return Some(["list-style-position", "list-style-image", "list-style-type"].map(&mut part).join(" ")),
        "font" => return Some(format!("{} {} {} / {} {}", part("font-style"), part("font-weight"), part("font-size"), part("line-height"), part("font-family")).replacen("normal ", "", 1).replacen("400 ", "", 1).replace(" / normal", "")),
        "background" => return Some(format!("{} {} {} {} / {}", part("background-color"), part("background-image"), part("background-repeat"), part("background-position"), part("background-size"))),
        _ => {}
    }
    plain(st, prop)
}

/// Grid lines, without the last ones that are automatic.
fn lines(v: &[String]) -> String {
    let n = v.iter().rposition(|l| l != "auto").map_or(1, |i| i + 1);
    v[..n].join(" / ")
}

fn side(p: &str) -> Option<usize> {
    ["top", "right", "bottom", "left"].iter().position(|s| p.contains(s))
}

/// A property whose value is in the style as it is.
fn plain(st: &Style, prop: &str) -> Option<String> {
    Some(match prop {
        "display" if st.flow_root && st.display == Display::Block => "flow-root".to_string(),
        "display" => st.display.name().to_string(),
        "position" => st.position.name().to_string(),
        "float" | "css-float" => st.float.name().to_string(),
        "clear" => st.clear.name().to_string(),
        "transition-duration" => list(&st.anim.t_time, |t| format!("{}s", t / 1000.0)),
        "transition-delay" => list(&st.anim.t_delay, |t| format!("{}s", t / 1000.0)),
        "transition-property" => list(&st.anim.which, |w| match w {
            crate::anim::Which::All => "all".to_string(),
            crate::anim::Which::None => "none".to_string(),
            crate::anim::Which::Props(n, _) => n.to_string(),
        }),
        "animation-name" => list(&st.anim.names, |n| n.as_deref().unwrap_or("none").to_string()),
        "animation-duration" => list(&st.anim.time, |t| format!("{}s", t / 1000.0)),
        "animation-delay" => list(&st.anim.delay, |t| format!("{}s", t / 1000.0)),
        "animation-iteration-count" => list(&st.anim.count, |c| if c.is_finite() { c.to_string() } else { "infinite".to_string() }),
        "animation-play-state" => list(&st.anim.paused, |p| if *p { "paused" } else { "running" }.to_string()),
        "pointer-events" => if st.pointer_events { "auto" } else { "none" }.to_string(),
        "visibility" => st.visibility.name().to_string(),
        "cursor" => st.cursor.name().to_string(),
        "overflow" | "overflow-x" | "overflow-y" => st.overflow.name().to_string(),
        "white-space" => st.white_space.name().to_string(),
        "text-align" => st.text_align.name().to_string(),
        "text-transform" => st.text_transform.name().to_string(),
        "z-index" => st.z_index.map(|z| z.to_string()).unwrap_or("auto".into()),
        "color" => color(st.color),
        "background-color" => color(st.background_color),
        "background-image" if st.bg.images.is_empty() => "none".to_string(),
        "background-image" => list(&st.bg.images, |i| match i {
            BgImage::None => "none".to_string(),
            BgImage::Url(u) => format!("url({})", quoted(u)),
            BgImage::Gradient(g) => gradient(g),
        }),
        "background-repeat" => list(&st.bg.repeats, |r| r.name().to_string()),
        "background-position" => list(&st.bg.positions, |p| format!("{} {}", size(p.0, "0%"), size(p.1, "0%"))),
        "background-position-x" => list(&st.bg.positions, |p| size(p.0, "0%")),
        "background-position-y" => list(&st.bg.positions, |p| size(p.1, "0%")),
        "background-size" => list(&st.bg.sizes, |s| match s {
            BgSize::Cover => "cover".to_string(),
            BgSize::Contain => "contain".to_string(),
            BgSize::Len(Size::Auto, Size::Auto) => "auto".to_string(),
            BgSize::Len(w, Size::Auto) => size(*w, "auto"),
            BgSize::Len(w, h) => format!("{} {}", size(*w, "auto"), size(*h, "auto")),
        }),
        "background-clip" | "-webkit-background-clip" => list(&st.bg.clips, |c| BOXES[*c as usize & 3].to_string()),
        "background-origin" => list(&st.bg.origins, |c| BOXES[*c as usize & 3].to_string()),
        "background-attachment" => if st.bg.fixed { "fixed" } else { "scroll" }.to_string(),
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
        "justify-content" => st.justify_content.name().to_string(),
        "align-content" => st.align_content.name().to_string(),
        "align-items" => st.align_items.name().to_string(),
        "justify-items" => st.justify_items.name().to_string(),
        "align-self" | "justify-self" => match if prop == "align-self" { st.align_self } else { st.justify_self } {
            css::Align::Normal => "auto".to_string(),
            a => a.name().to_string(),
        },
        "row-gap" | "grid-row-gap" => size(st.gap.0, "normal"),
        "column-gap" | "grid-column-gap" => size(st.gap.1, "normal"),
        "column-count" => st.columns.0.map_or("auto".to_string(), |n| n.to_string()),
        "column-width" => st.columns.1.map_or("auto".to_string(), px),
        "column-rule-width" => px(if matches!(st.column_rule.1, crate::css::BorderStyle::None | crate::css::BorderStyle::Hidden) { 0.0 } else { st.column_rule.0 }),
        "column-rule-style" => st.column_rule.1.name().to_string(),
        "column-rule-color" => color(st.column_rule.2.unwrap_or(st.color)),
        "column-span" => if st.column_span { "all" } else { "none" }.to_string(),
        "break-inside" => if st.breaks.0 { "avoid" } else { "auto" }.to_string(),
        "break-before" => if st.breaks.1 { "column" } else { "auto" }.to_string(),
        "break-after" => if st.breaks.2 { "column" } else { "auto" }.to_string(),
        "grid-template-columns" => tracks(&st.grid_columns, None),
        "grid-template-rows" => tracks(&st.grid_rows, None),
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
        "aspect-ratio" => if st.aspect_ratio > 0.0 { format!("{} / 1", st.aspect_ratio) } else { "auto".to_string() },
        "appearance" | "-webkit-appearance" => if st.bare { "none" } else { "auto" }.to_string(),
        "text-overflow" => if st.text_ellipsis { "ellipsis" } else { "clip" }.to_string(),
        "text-decoration" | "text-decoration-line" => {
            let on: Vec<&str> = [(1, "underline"), (2, "overline"), (4, "line-through")].into_iter().filter(|(bit, _)| st.text_decoration & bit != 0).map(|(_, n)| n).collect();
            if on.is_empty() { "none".to_string() } else { on.join(" ") }
        }
        "outline-width" => px(st.outline.0),
        "outline-style" => st.outline.1.name().to_string(),
        "outline-color" => color(st.outline.2.unwrap_or(st.color)),
        "outline-offset" => px(st.outline.3),
        "list-style-type" => st.list_style_type.name().to_string(),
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
        "direction" => "ltr".to_string(),
        "writing-mode" => "horizontal-tb".to_string(),
        p if p.starts_with("border-") && p.ends_with("-radius") => size(st.radius[CORNERS.iter().position(|c| p.contains(c))?], "0px"),
        "font-size" => px(st.font_size),
        "font-weight" => st.font_weight.to_string(),
        "font-style" => if st.italic { "italic" } else { "normal" }.to_string(),
        "font-family" => list(&st.font_family, |f| if f.contains(' ') { quoted(f) } else { f.clone() }),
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
        "opacity" => st.opacity.to_string(),
        "text-indent" => size(st.text_indent, "0px"),
        "letter-spacing" => if st.letter_spacing == 0.0 { "normal".to_string() } else { px(st.letter_spacing) },
        "word-spacing" => px(st.word_spacing),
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
        _ => return None,
    })
}
