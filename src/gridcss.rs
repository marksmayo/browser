//! The values of the grid properties: track lists with line names, areas, and where items go.

use crate::css::{len_pct, Len, Prop, Tok, Val};
use std::rc::Rc;

/// How large a track may be, on one side of `minmax()`. `L` is a length, computed or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bound<L> {
    Len(L),
    Fr(f32),
    Auto,
    Min,
    Max,
    Fit(L),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track<L> {
    pub min: Bound<L>,
    pub max: Bound<L>,
}

/// `repeat(auto-fill, ...)` or `repeat(auto-fit, ...)`: as many of these tracks as fit.
#[derive(Clone, Debug, PartialEq)]
pub struct Repeat<L> {
    /// Which of the other tracks they come before.
    pub at: usize,
    pub tracks: Vec<Track<L>>,
    pub names: Vec<(Rc<str>, usize)>,
    /// Do tracks that stay empty go away?
    pub fit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Template<L> {
    pub tracks: Vec<Track<L>>,
    /// Names of lines, with the number of the line counted from 0.
    pub names: Vec<(Rc<str>, usize)>,
    pub repeat: Option<Repeat<L>>,
    pub subgrid: bool,
}

impl<L> Template<L> {
    pub fn none() -> Template<L> {
        Template { tracks: Vec::new(), names: Vec::new(), repeat: None, subgrid: false }
    }
    /// The same with every length turned into another kind.
    pub fn map<M>(&self, f: &impl Fn(&L) -> M) -> Template<M> {
        let list = |t: &[Track<L>]| t.iter().map(|t| t.map(f)).collect();
        Template {
            tracks: list(&self.tracks),
            names: self.names.clone(),
            repeat: self.repeat.as_ref().map(|r| Repeat { at: r.at, tracks: list(&r.tracks), names: r.names.clone(), fit: r.fit }),
            subgrid: self.subgrid,
        }
    }
}

impl<L> Track<L> {
    pub fn map<M>(&self, f: &impl Fn(&L) -> M) -> Track<M> {
        let one = |b: &Bound<L>| match b {
            Bound::Len(l) => Bound::Len(f(l)),
            Bound::Fr(n) => Bound::Fr(*n),
            Bound::Auto => Bound::Auto,
            Bound::Min => Bound::Min,
            Bound::Max => Bound::Max,
            Bound::Fit(l) => Bound::Fit(f(l)),
        };
        Track { min: one(&self.min), max: one(&self.max) }
    }
}

/// `grid-template-areas`: each area's rows and columns, as first and last-plus-one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Areas {
    pub rows: usize,
    pub cols: usize,
    /// Name, first column, end column, first row, end row.
    pub list: Vec<(Rc<str>, [usize; 4])>,
}

/// Where a grid item starts or ends.
#[derive(Clone, Debug, PartialEq)]
pub enum GridLine {
    Auto,
    Line(i32),
    Span(i32),
    /// The so-manieth line of this name.
    Named(Rc<str>, i32),
    /// As far as the so-manieth line of this name.
    Until(Rc<str>, i32),
    /// Just a name: an area's edge, else the first line of the name.
    Area(Rc<str>),
}

fn bound(t: &Tok) -> Option<Bound<Len>> {
    Some(match t {
        Tok::Dim(n, u) if u.eq_ignore_ascii_case("fr") => Bound::Fr(n.max(0.0)),
        Tok::Ident(k) => match k.to_ascii_lowercase().as_str() {
            "auto" => Bound::Auto,
            "min-content" => Bound::Min,
            "max-content" => Bound::Max,
            _ => return None,
        },
        other => Bound::Len(len_pct(other).filter(|l| !matches!(l, Len::Px(v) | Len::Pct(v) | Len::Em(v) | Len::Rem(v) if *v < 0.0))?),
    })
}

fn track(t: &Tok) -> Option<Track<Len>> {
    if let Tok::Function(f, args) = t {
        let args: Vec<&Tok> = args.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        if f.eq_ignore_ascii_case("minmax") {
            let [a, Tok::Comma, b] = args[..] else { return None };
            let min = bound(a).filter(|b| !matches!(b, Bound::Fr(_)))?;
            return Some(Track { min, max: bound(b)? });
        }
        if f.eq_ignore_ascii_case("fit-content") {
            let [a] = args[..] else { return None };
            return Some(Track { min: Bound::Auto, max: Bound::Fit(len_pct(a)?) });
        }
    }
    let b = bound(t)?;
    Some(Track { min: if matches!(b, Bound::Fr(_)) { Bound::Auto } else { b }, max: b })
}

fn names(toks: &[Tok], at: usize, out: &mut Vec<(Rc<str>, usize)>) {
    out.extend(toks.iter().filter_map(|t| match t {
        Tok::Ident(n) => Some((Rc::from(n.as_str()), at)),
        _ => None,
    }));
}

pub fn template(v: &[&Tok]) -> Option<Template<Len>> {
    let mut out = Template::none();
    match v {
        [Tok::Ident(k)] if k.eq_ignore_ascii_case("none") || k.eq_ignore_ascii_case("masonry") => return Some(out),
        [Tok::Ident(k), rest @ ..] if k.eq_ignore_ascii_case("subgrid") => {
            out.subgrid = true;
            for (i, t) in rest.iter().enumerate() {
                if let Tok::Square(n) = t {
                    names(n, i, &mut out.names);
                }
            }
            return Some(out);
        }
        [] => return None,
        _ => {}
    }
    for t in v {
        match t {
            Tok::Square(n) => names(n, out.tracks.len(), &mut out.names),
            Tok::Function(f, args) if f.eq_ignore_ascii_case("repeat") => {
                let comma = args.iter().position(|t| matches!(t, Tok::Comma))?;
                let count = args[..comma].iter().find(|t| !matches!(t, Tok::Ws))?;
                let (mut list, mut called) = (Vec::new(), Vec::new());
                for t in args[comma + 1..].iter().filter(|t| !matches!(t, Tok::Ws)) {
                    match t {
                        Tok::Square(n) => names(n, list.len(), &mut called),
                        t => list.push(track(t)?),
                    }
                }
                if list.is_empty() {
                    return None;
                }
                match count {
                    Tok::Num(n, true) if *n >= 1.0 => {
                        for _ in 0..(*n as usize).min(1000 / list.len()).max(1) {
                            let at = out.tracks.len();
                            out.names.extend(called.iter().map(|(n, i)| (n.clone(), at + i)));
                            out.tracks.extend_from_slice(&list);
                        }
                    }
                    Tok::Ident(k) if out.repeat.is_none() && (k.eq_ignore_ascii_case("auto-fill") || k.eq_ignore_ascii_case("auto-fit")) => {
                        out.repeat = Some(Repeat { at: out.tracks.len(), tracks: list, names: called, fit: k.eq_ignore_ascii_case("auto-fit") });
                    }
                    _ => return None,
                }
            }
            t => out.tracks.push(track(t)?),
        }
    }
    Some(out)
}

pub fn areas<'a>(rows: impl Iterator<Item = &'a str>) -> Option<Areas> {
    let mut out = Areas::default();
    let mut found: Vec<(Rc<str>, [usize; 4], usize)> = Vec::new();
    for row in rows {
        let cells: Vec<&str> = row.split_ascii_whitespace().collect();
        if cells.is_empty() || (out.rows > 0 && cells.len() != out.cols) {
            return None;
        }
        out.cols = cells.len();
        for (c, name) in cells.iter().enumerate().filter(|(_, n)| !n.chars().all(|c| c == '.')) {
            let r = out.rows;
            match found.iter_mut().find(|f| &*f.0 == *name) {
                Some((_, b, n)) => {
                    *b = [b[0].min(c), b[1].max(c + 1), b[2].min(r), b[3].max(r + 1)];
                    *n += 1;
                }
                None => found.push((Rc::from(*name), [c, c + 1, r, r + 1], 1)),
            }
        }
        out.rows += 1;
    }
    // Every area has to be a filled rectangle.
    if out.rows == 0 || found.iter().any(|(_, b, n)| (b[1] - b[0]) * (b[3] - b[2]) != *n) {
        return None;
    }
    out.list = found.into_iter().map(|(n, b, _)| (n, b)).collect();
    Some(out)
}

pub fn line(v: &[&Tok]) -> Option<GridLine> {
    let (mut span, mut num, mut name) = (false, None, None);
    for t in v {
        match t {
            Tok::Ident(k) if k.eq_ignore_ascii_case("span") && !span => span = true,
            Tok::Ident(k) if k.eq_ignore_ascii_case("auto") && v.len() == 1 => return Some(GridLine::Auto),
            Tok::Num(n, true) if *n != 0.0 && num.is_none() => num = Some((*n as i32).clamp(-10_000, 10_000)),
            Tok::Ident(k) if name.is_none() => name = Some(Rc::from(k.as_str())),
            _ => return None,
        }
    }
    Some(match (span, num, name) {
        (true, Some(n), _) if n < 0 => return None,
        (true, n, Some(name)) => GridLine::Until(name, n.unwrap_or(1)),
        (true, Some(n), None) => GridLine::Span(n),
        (false, Some(n), Some(name)) => GridLine::Named(name, n),
        (false, Some(n), None) => GridLine::Line(n),
        (false, None, Some(name)) => GridLine::Area(name),
        _ => return None,
    })
}

fn slashes<'a, 'b>(v: &'a [&'b Tok]) -> Vec<&'a [&'b Tok]> {
    v.split(|t| matches!(t, Tok::Delim('/'))).collect()
}

/// A line left out is the same name as its opposite, if that is only a name.
fn missing(other: &GridLine) -> GridLine {
    if let GridLine::Area(n) = other { GridLine::Area(n.clone()) } else { GridLine::Auto }
}

fn flow(v: &[&Tok]) -> Option<(bool, bool)> {
    let (mut column, mut dense, mut way) = (false, false, false);
    for t in v {
        match t {
            Tok::Ident(k) if !way && matches!(k.to_ascii_lowercase().as_str(), "row" | "column") => (column, way) = (k.eq_ignore_ascii_case("column"), true),
            Tok::Ident(k) if !dense && k.eq_ignore_ascii_case("dense") => dense = true,
            _ => return None,
        }
    }
    (way || dense).then_some((column, dense))
}

fn auto_tracks(v: &[&Tok]) -> Option<Vec<Track<Len>>> {
    if v.is_empty() { None } else { v.iter().map(|t| track(t)).collect() }
}

type Out = Vec<(Prop, Val)>;

/// `grid-template`: areas with their rows, or rows, then columns.
fn whole(v: &[&Tok], out: &mut Out) -> Option<()> {
    use Prop as P;
    let parts = slashes(v);
    let given = |t: Template<Len>| Val::GridTemplate(Rc::new(t));
    if v.iter().any(|t| matches!(t, Tok::Str(_))) {
        if parts.len() > 2 {
            return None;
        }
        let mut rows = Template::none();
        let mut open = false;
        for t in parts[0] {
            match t {
                Tok::Square(n) => names(n, rows.tracks.len(), &mut rows.names),
                Tok::Str(_) => {
                    rows.tracks.push(Track { min: Bound::Auto, max: Bound::Auto });
                    open = true;
                }
                t if open => {
                    *rows.tracks.last_mut()? = track(t)?;
                    open = false;
                }
                _ => return None,
            }
        }
        let a = areas(parts[0].iter().filter_map(|t| if let Tok::Str(s) = t { Some(s.as_str()) } else { None }))?;
        let cols = parts.get(1).map_or(Some(Template::none()), |c| template(c))?;
        out.extend([(P::GridTemplateRows, given(rows)), (P::GridTemplateColumns, given(cols)), (P::GridTemplateAreas, Val::GridAreas(Some(Rc::new(a))))]);
        return Some(());
    }
    let (rows, cols) = match parts[..] {
        [[Tok::Ident(k)]] if k.eq_ignore_ascii_case("none") => (Template::none(), Template::none()),
        [r, c] => (template(r)?, template(c)?),
        _ => return None,
    };
    out.extend([(P::GridTemplateRows, given(rows)), (P::GridTemplateColumns, given(cols)), (P::GridTemplateAreas, Val::GridAreas(None))]);
    Some(())
}

/// Read one of the grid properties; `None` if the value makes no sense.
pub fn declaration(name: &str, v: &[&Tok], out: &mut Out) -> Option<()> {
    use Prop as P;
    match name {
        "grid-template-columns" => out.push((P::GridTemplateColumns, Val::GridTemplate(Rc::new(template(v)?)))),
        "grid-template-rows" => out.push((P::GridTemplateRows, Val::GridTemplate(Rc::new(template(v)?)))),
        "grid-template-areas" => {
            let a = match v {
                [Tok::Ident(k)] if k.eq_ignore_ascii_case("none") => None,
                _ => {
                    let rows: Option<Vec<&str>> = v.iter().map(|t| if let Tok::Str(s) = t { Some(s.as_str()) } else { None }).collect();
                    Some(Rc::new(areas(rows?.into_iter())?))
                }
            };
            out.push((P::GridTemplateAreas, Val::GridAreas(a)));
        }
        "grid-auto-columns" => out.push((P::GridAutoColumns, Val::GridTracks(auto_tracks(v)?.into()))),
        "grid-auto-rows" => out.push((P::GridAutoRows, Val::GridTracks(auto_tracks(v)?.into()))),
        "grid-auto-flow" => {
            let (column, dense) = flow(v)?;
            out.push((P::GridAutoFlow, Val::GridFlow(column, dense)));
        }
        "grid-column-start" => out.push((P::GridColumnStart, Val::GridLine(line(v)?))),
        "grid-column-end" => out.push((P::GridColumnEnd, Val::GridLine(line(v)?))),
        "grid-row-start" => out.push((P::GridRowStart, Val::GridLine(line(v)?))),
        "grid-row-end" => out.push((P::GridRowEnd, Val::GridLine(line(v)?))),
        "grid-column" | "grid-row" => {
            let parts = slashes(v);
            if parts.len() > 2 {
                return None;
            }
            let start = line(parts[0])?;
            let end = parts.get(1).map_or(Some(missing(&start)), |p| line(p))?;
            let (a, b) = if name == "grid-column" { (P::GridColumnStart, P::GridColumnEnd) } else { (P::GridRowStart, P::GridRowEnd) };
            out.extend([(a, Val::GridLine(start)), (b, Val::GridLine(end))]);
        }
        "grid-area" => {
            let parts: Vec<GridLine> = slashes(v).into_iter().map(line).collect::<Option<_>>()?;
            if parts.len() > 4 {
                return None;
            }
            // Row start, column start, row end, column end.
            let row = parts[0].clone();
            let col = parts.get(1).cloned().unwrap_or_else(|| missing(&row));
            let row_end = parts.get(2).cloned().unwrap_or_else(|| missing(&row));
            let col_end = parts.get(3).cloned().unwrap_or_else(|| missing(&col));
            out.extend([(P::GridRowStart, row), (P::GridColumnStart, col), (P::GridRowEnd, row_end), (P::GridColumnEnd, col_end)].map(|(p, l)| (p, Val::GridLine(l))));
        }
        "grid-template" => whole(v, out)?,
        "grid" => {
            let parts = slashes(v);
            let auto = |p: &[&Tok]| p.iter().position(|t| matches!(t, Tok::Ident(k) if k.eq_ignore_ascii_case("auto-flow")));
            let plain: Rc<[Track<Len>]> = Rc::from(vec![Track { min: Bound::Auto, max: Bound::Auto }]);
            let (mut rows, mut cols, mut way) = (plain.clone(), plain, (false, false));
            let side = parts.iter().position(|p| auto(p).is_some());
            if let (Some(s), 2) = (side, parts.len()) {
                // One side is given; the other makes its tracks as items need them.
                let mut rest: Vec<&Tok> = parts[s].to_vec();
                rest.remove(auto(parts[s])?);
                let dense = rest.iter().position(|t| matches!(t, Tok::Ident(k) if k.eq_ignore_ascii_case("dense")));
                if let Some(d) = dense {
                    rest.remove(d);
                }
                way = (s == 1, dense.is_some());
                if !rest.is_empty() {
                    *(if s == 0 { &mut rows } else { &mut cols }) = auto_tracks(&rest)?.into();
                }
                let given = Val::GridTemplate(Rc::new(template(parts[1 - s])?));
                let none = Val::GridTemplate(Rc::new(Template::none()));
                let (r, c) = if s == 0 { (none, given) } else { (given, none) };
                out.extend([(P::GridTemplateRows, r), (P::GridTemplateColumns, c), (P::GridTemplateAreas, Val::GridAreas(None))]);
            } else {
                whole(v, out)?;
            }
            out.extend([(P::GridAutoRows, Val::GridTracks(rows)), (P::GridAutoColumns, Val::GridTracks(cols)), (P::GridAutoFlow, Val::GridFlow(way.0, way.1))]);
        }
        _ => return None,
    }
    Some(())
}
