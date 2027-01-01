//! The values of the grid properties: track lists with line names, areas, and where items go.

use crate::css::{len_pct, tokenize, Len, Prop, Tok, Val};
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

/// How often tracks are repeated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Times {
    N(usize),
    /// As often as they fit; `true` for `auto-fit`.
    Auto(bool),
}

/// A piece of a track list as it was written.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Names(Vec<Rc<str>>),
    /// The so-manieth track of the list, or of the automatic repetition if it is in that.
    Track(usize),
    Repeat(Times, Vec<Part>),
}

/// `repeat(auto-fill, ...)` or `repeat(auto-fit, ...)`: as many of these tracks as fit.
#[derive(Clone, Debug, PartialEq)]
pub struct Repeat<L> {
    /// Which of the other tracks they come before.
    pub at: usize,
    pub tracks: Vec<Track<L>>,
    pub names: Vec<(Rc<str>, usize)>,
    /// How many of the other names are written before them.
    pub after: usize,
    /// Of a subgrid: how many lines each repetition has names for.
    pub lists: usize,
    /// Do tracks that stay empty go away?
    pub fit: bool,
}

/// Lines further from the first than this do not count, so that no page asks for more tracks than can be kept.
pub const MOST_LINES: i32 = 10_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Template<L> {
    pub tracks: Vec<Track<L>>,
    /// Names of lines, with the number of the line counted from 0.
    pub names: Vec<(Rc<str>, usize)>,
    pub repeat: Option<Repeat<L>>,
    pub subgrid: bool,
    /// Of a subgrid: how many lines it has names for, those of a repetition aside.
    pub lists: usize,
    /// The list as it was written.
    pub parts: Rc<[Part]>,
}

impl<L> Template<L> {
    pub fn none() -> Template<L> {
        Template { tracks: Vec::new(), names: Vec::new(), repeat: None, subgrid: false, lists: 0, parts: Rc::new([]) }
    }
    /// The same with every length turned into another kind.
    pub fn map<M>(&self, f: &impl Fn(&L) -> M) -> Template<M> {
        let list = |t: &[Track<L>]| t.iter().map(|t| t.map(f)).collect();
        Template {
            tracks: list(&self.tracks),
            names: self.names.clone(),
            repeat: self.repeat.as_ref().map(|r| Repeat { at: r.at, tracks: list(&r.tracks), names: r.names.clone(), after: r.after, lists: r.lists, fit: r.fit }),
            subgrid: self.subgrid,
            lists: self.lists,
            parts: self.parts.clone(),
        }
    }

    /// The names of the lines with the repetition written out `n` times.
    pub fn names_for(&self, n: usize) -> Vec<(Rc<str>, i32)> {
        let Some(r) = &self.repeat else { return self.names.iter().map(|(name, i)| (name.clone(), *i as i32)).collect() };
        let each = if self.subgrid { r.lists } else { r.tracks.len() };
        let mut out: Vec<(Rc<str>, i32)> = self.names[..r.after].iter().map(|(name, i)| (name.clone(), *i as i32)).collect();
        for i in 0..n {
            out.extend(r.names.iter().map(|(name, k)| (name.clone(), (r.at + i * each + k) as i32)));
        }
        out.extend(self.names[r.after..].iter().map(|(name, i)| (name.clone(), (i + n * each) as i32)));
        out
    }

    /// How often a subgrid repeats names to have some for the lines of so many tracks.
    pub fn line_repeats(&self, tracks: usize) -> usize {
        self.repeat.as_ref().map_or(0, |r| (tracks + 1).saturating_sub(self.lists) / r.lists.max(1))
    }

    /// How many lines a subgrid has names for.
    pub fn lines_named(&self) -> usize {
        self.lists + self.repeat.as_ref().map_or(0, |r| r.lists)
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

/// Names that a line cannot have.
fn reserved(k: &str) -> bool {
    ["auto", "span", "inherit", "initial", "unset", "revert", "revert-layer", "default"].iter().any(|r| k.eq_ignore_ascii_case(r))
}

fn bound(t: &Tok) -> Option<Bound<Len>> {
    Some(match t {
        Tok::Dim(n, u) if u.eq_ignore_ascii_case("fr") => Bound::Fr(Some(*n).filter(|n| *n >= 0.0)?),
        Tok::Ident(k) => match k.to_ascii_lowercase().as_str() {
            "auto" => Bound::Auto,
            "min-content" => Bound::Min,
            "max-content" => Bound::Max,
            _ => return None,
        },
        other => Bound::Len(length(other)?),
    })
}

fn length(t: &Tok) -> Option<Len> {
    len_pct(t).filter(|l| !matches!(l, Len::Px(v) | Len::Pct(v) | Len::Em(v) | Len::Rem(v) | Len::Vw(v) | Len::Vh(v) if *v < 0.0))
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
            return Some(Track { min: Bound::Auto, max: Bound::Fit(length(a)?) });
        }
    }
    let b = bound(t)?;
    Some(Track { min: if matches!(b, Bound::Fr(_)) { Bound::Auto } else { b }, max: b })
}

fn names(toks: &[Tok]) -> Option<Vec<Rc<str>>> {
    let mut out = Vec::new();
    for t in toks {
        match t {
            Tok::Ident(n) if !reserved(n) => out.push(Rc::from(n.as_str())),
            Tok::Ws => {}
            _ => return None,
        }
    }
    Some(out)
}

/// A row of tracks, with no two sets of names side by side. They are numbered from `at`.
fn run(toks: &[&Tok], at: usize) -> Option<(Vec<Part>, Vec<Track<Len>>)> {
    let (mut parts, mut tracks) = (Vec::new(), Vec::new());
    for t in toks {
        match t {
            Tok::Square(_) if matches!(parts.last(), Some(Part::Names(_))) => return None,
            Tok::Square(n) => parts.push(Part::Names(names(n)?)),
            t => {
                parts.push(Part::Track(at + tracks.len()));
                tracks.push(track(t)?);
            }
        }
    }
    Some((parts, tracks))
}

/// The names of the lines in a list, with the number of the line counted from `at`.
fn lines_in(parts: &[Part], at: usize, out: &mut Vec<(Rc<str>, usize)>) {
    let mut n = at;
    for p in parts {
        match p {
            Part::Names(l) => out.extend(l.iter().map(|name| (name.clone(), n))),
            _ => n += 1,
        }
    }
}

/// The parts of `repeat()`: how often, and what.
fn repetition(args: &[Tok]) -> Option<(Times, Vec<&Tok>)> {
    let comma = args.iter().position(|t| matches!(t, Tok::Comma))?;
    let count: Vec<&Tok> = args[..comma].iter().filter(|t| !matches!(t, Tok::Ws)).collect();
    let times = match count[..] {
        [Tok::Num(n, true)] if *n >= 1.0 => Times::N(*n as usize),
        [Tok::Ident(k)] if k.eq_ignore_ascii_case("auto-fill") => Times::Auto(false),
        [Tok::Ident(k)] if k.eq_ignore_ascii_case("auto-fit") => Times::Auto(true),
        _ => return None,
    };
    Some((times, args[comma + 1..].iter().filter(|t| !matches!(t, Tok::Ws)).collect()))
}

fn subgrid(rest: &[&Tok]) -> Option<Template<Len>> {
    let mut out = Template { subgrid: true, ..Template::none() };
    let mut parts = Vec::new();
    for t in rest {
        match t {
            Tok::Square(n) => {
                let l = names(n)?;
                out.names.extend(l.iter().map(|n| (n.clone(), out.lists)));
                out.lists += 1;
                parts.push(Part::Names(l));
            }
            Tok::Function(f, args) if f.eq_ignore_ascii_case("repeat") => {
                let (times, list) = repetition(args)?;
                let lists: Vec<Vec<Rc<str>>> = list.iter().map(|t| if let Tok::Square(n) = t { names(n) } else { None }).collect::<Option<_>>()?;
                let called = || lists.iter().enumerate().flat_map(|(i, l)| l.iter().map(move |n| (n.clone(), i)));
                match times {
                    _ if lists.is_empty() => return None,
                    Times::N(n) => {
                        for _ in 0..n.min((MOST_LINES as usize / lists.len()).max(1)) {
                            out.names.extend(called().map(|(n, i)| (n, out.lists + i)));
                            out.lists += lists.len();
                        }
                    }
                    Times::Auto(false) if out.repeat.is_none() => {
                        out.repeat = Some(Repeat { at: out.lists, tracks: Vec::new(), names: called().collect(), after: out.names.len(), lists: lists.len(), fit: false });
                    }
                    _ => return None,
                }
                parts.push(Part::Repeat(times, lists.into_iter().map(Part::Names).collect()));
            }
            _ => return None,
        }
    }
    out.parts = parts.into();
    Some(out)
}

pub fn template(v: &[&Tok]) -> Option<Template<Len>> {
    let mut out = Template::none();
    match v {
        [Tok::Ident(k)] if k.eq_ignore_ascii_case("none") => return Some(out),
        [Tok::Ident(k), rest @ ..] if k.eq_ignore_ascii_case("subgrid") => return subgrid(rest),
        _ => {}
    }
    let mut parts: Vec<Part> = Vec::new();
    for t in v {
        match t {
            Tok::Square(_) if matches!(parts.last(), Some(Part::Names(_))) => return None,
            Tok::Square(n) => {
                let l = names(n)?;
                out.names.extend(l.iter().map(|n| (n.clone(), out.tracks.len())));
                parts.push(Part::Names(l));
            }
            Tok::Function(f, args) if f.eq_ignore_ascii_case("repeat") => {
                let (times, list) = repetition(args)?;
                let at = if let Times::N(_) = times { out.tracks.len() } else { 0 };
                let (inner, list) = run(&list, at)?;
                if list.is_empty() {
                    return None;
                }
                match times {
                    Times::N(n) => {
                        for _ in 0..n.min((MOST_LINES as usize / list.len()).max(1)) {
                            lines_in(&inner, out.tracks.len(), &mut out.names);
                            out.tracks.extend_from_slice(&list);
                        }
                    }
                    Times::Auto(fit) if out.repeat.is_none() => {
                        let mut called = Vec::new();
                        lines_in(&inner, 0, &mut called);
                        out.repeat = Some(Repeat { at: out.tracks.len(), tracks: list, names: called, after: out.names.len(), lists: 0, fit });
                    }
                    _ => return None,
                }
                parts.push(Part::Repeat(times, inner));
            }
            t => {
                parts.push(Part::Track(out.tracks.len()));
                out.tracks.push(track(t)?);
            }
        }
    }
    // Names alone are no list; and how many tracks fit can be told only if all have a size of their own.
    let fixed = |t: &Track<Len>| matches!(t.min, Bound::Len(_)) || matches!(t.max, Bound::Len(_));
    if out.tracks.is_empty() && out.repeat.is_none() || out.repeat.as_ref().is_some_and(|r| !out.tracks.iter().chain(&r.tracks).all(fixed)) {
        return None;
    }
    out.parts = parts.into();
    Some(out)
}

/// The names in one row of `grid-template-areas`; none for an empty cell.
fn cells(row: &str) -> Option<Vec<Option<&str>>> {
    let mut out = Vec::new();
    let named = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii();
    let mut rest = row.trim_start();
    while let Some(c) = rest.chars().next() {
        let same: &dyn Fn(char) -> bool = if c == '.' { &|c| c == '.' } else { &named };
        let end = rest.find(|c| !same(c)).unwrap_or(rest.len());
        if end == 0 {
            return None;
        }
        out.push((c != '.').then_some(&rest[..end]));
        rest = rest[end..].trim_start();
    }
    Some(out)
}

pub fn areas<'a>(rows: impl Iterator<Item = &'a str>) -> Option<Areas> {
    let mut out = Areas::default();
    let mut found: Vec<(Rc<str>, [usize; 4], usize)> = Vec::new();
    for row in rows {
        let cells = cells(row)?;
        if cells.is_empty() || (out.rows > 0 && cells.len() != out.cols) {
            return None;
        }
        out.cols = cells.len();
        for (c, name) in cells.iter().enumerate().filter_map(|(c, n)| n.map(|n| (c, n))) {
            let r = out.rows;
            match found.iter_mut().find(|f| &*f.0 == name) {
                Some((_, b, n)) => {
                    *b = [b[0].min(c), b[1].max(c + 1), b[2].min(r), b[3].max(r + 1)];
                    *n += 1;
                }
                None => found.push((Rc::from(name), [c, c + 1, r, r + 1], 1)),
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
    // "span" stands before or after the rest.
    if v.len() == 3 && matches!(v[1], Tok::Ident(k) if k.eq_ignore_ascii_case("span")) {
        return None;
    }
    for t in v {
        match t {
            Tok::Ident(k) if k.eq_ignore_ascii_case("span") && !span => span = true,
            Tok::Ident(k) if k.eq_ignore_ascii_case("auto") && v.len() == 1 => return Some(GridLine::Auto),
            Tok::Num(n, true) if *n != 0.0 && num.is_none() => num = Some((*n as i32).clamp(-MOST_LINES, MOST_LINES)),
            Tok::Ident(k) if name.is_none() && !reserved(k) => name = Some(Rc::from(k.as_str())),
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

/// `grid-template` taken apart into the values of the rows, the columns and the areas.
fn whole(v: &[&Tok]) -> Option<[Vec<Tok>; 3]> {
    let parts = slashes(v);
    let none = || vec![Tok::Ident("none".into())];
    let own = |p: &[&Tok]| p.iter().map(|t| (*t).clone()).collect::<Vec<Tok>>();
    if !v.iter().any(|t| matches!(t, Tok::Str(_))) {
        return match parts[..] {
            [[Tok::Ident(k)]] if k.eq_ignore_ascii_case("none") => Some([none(), none(), none()]),
            [r, c] => Some([own(r), own(c), none()]),
            _ => None,
        };
    }
    if parts.len() > 2 || parts.get(1).is_some_and(|c| !c.iter().any(|t| track(t).is_some()) || c.iter().any(|t| track(t).is_none() && !matches!(t, Tok::Square(_)))) {
        return None;
    }
    // [ <line-names>? <string> <track-size>? <line-names>? ]+
    let (mut rows, mut strings): (Vec<Tok>, Vec<Tok>) = (Vec::new(), Vec::new());
    let mut open = false;
    let mut called = 0;
    for t in parts[0] {
        match t {
            Tok::Square(n) => {
                called += 1;
                if called > if strings.is_empty() { 1 } else { 2 } {
                    return None;
                }
                if std::mem::take(&mut open) {
                    rows.push(Tok::Ident("auto".into()));
                }
                match rows.last_mut() {
                    Some(Tok::Square(l)) => {
                        l.push(Tok::Ws);
                        l.extend_from_slice(n);
                    }
                    _ => rows.push((*t).clone()),
                }
            }
            Tok::Str(_) => {
                if std::mem::replace(&mut open, true) {
                    rows.push(Tok::Ident("auto".into()));
                }
                called = 0;
                strings.push((*t).clone());
            }
            t if open && track(t).is_some() => {
                rows.push((*t).clone());
                open = false;
            }
            _ => return None,
        }
    }
    if open {
        rows.push(Tok::Ident("auto".into()));
    }
    if called > 1 {
        return None;
    }
    Some([rows, parts.get(1).map_or_else(none, |c| own(c)), strings])
}

fn is_word(t: &Tok, word: &str) -> bool {
    matches!(t, Tok::Ident(k) if k.eq_ignore_ascii_case(word))
}

/// The longhands that `grid` sets, in the order of their values here.
pub const WHOLE: [&str; 6] = ["grid-template-rows", "grid-template-columns", "grid-template-areas", "grid-auto-rows", "grid-auto-columns", "grid-auto-flow"];

/// `grid` taken apart into the values of its longhands.
fn all(v: &[&Tok]) -> Option<[Vec<Tok>; 6]> {
    let parts = slashes(v);
    let word = |k: &str| vec![Tok::Ident(k.into())];
    let Some(side) = parts.iter().position(|p| p.iter().take(2).any(|t| is_word(t, "auto-flow"))) else {
        let [rows, cols, areas] = whole(v)?;
        return Some([rows, cols, areas, word("auto"), word("auto"), word("row")]);
    };
    // One side is given; the other makes its tracks as items need them.
    if parts.len() != 2 {
        return None;
    }
    let dense = parts[side].iter().take(2).any(|t| is_word(t, "dense"));
    if !dense && !is_word(parts[side][0], "auto-flow") {
        return None;
    }
    let rest: Vec<Tok> = parts[side][if dense { 2 } else { 1 }..].iter().map(|t| (*t).clone()).collect();
    let rest = if rest.is_empty() { word("auto") } else { rest };
    let given: Vec<Tok> = parts[1 - side].iter().map(|t| (*t).clone()).collect();
    let mut way = word(if side == 1 { "column" } else { "row" });
    if dense {
        way.extend(word("dense"));
    }
    Some(if side == 0 { [word("none"), given, word("none"), rest, word("auto"), way] } else { [given, word("none"), word("none"), word("auto"), rest, way] })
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
        "grid-template" | "grid" => {
            let parts: Vec<Vec<Tok>> = if name == "grid" { all(v)?.into() } else { whole(v)?.into() };
            for (p, v) in WHOLE.iter().zip(&parts) {
                declaration(p, &v.iter().collect::<Vec<_>>(), out)?;
            }
        }
        _ => return None,
    }
    Some(())
}

// ───────────────────────────── as text ─────────────────────────────

fn names_text(toks: &[Tok]) -> String {
    format!("[{}]", toks.iter().filter_map(|t| if let Tok::Ident(n) = t { Some(crate::computed::ident(n)) } else { None }).collect::<Vec<_>>().join(" "))
}

fn track_text(t: &Tok) -> String {
    match t {
        Tok::Ident(k) => k.to_ascii_lowercase(),
        Tok::Num(0.0, _) => "0px".to_string(),
        Tok::Dim(n, u) => format!("{n}{}", u.to_ascii_lowercase()),
        Tok::Function(f, args) if f.eq_ignore_ascii_case("minmax") || f.eq_ignore_ascii_case("fit-content") => {
            format!("{}({})", f.to_ascii_lowercase(), args.iter().filter(|t| !matches!(t, Tok::Ws | Tok::Comma)).map(track_text).collect::<Vec<_>>().join(", "))
        }
        t => crate::computed::text(std::slice::from_ref(t)),
    }
}

/// A track list as the style sheet has it, told in the usual way.
fn list_text<'a>(v: impl IntoIterator<Item = &'a Tok>, lines_only: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    for t in v {
        match t {
            Tok::Ws => {}
            Tok::Square(n) if !lines_only && !n.iter().any(|t| matches!(t, Tok::Ident(_))) => {}
            Tok::Square(n) => out.push(names_text(n)),
            Tok::Function(f, args) if f.eq_ignore_ascii_case("repeat") => {
                let comma = args.iter().position(|t| matches!(t, Tok::Comma)).unwrap_or(0);
                out.push(format!("repeat({}, {})", crate::computed::text(&args[..comma]).trim().to_ascii_lowercase(), list_text(&args[(comma + 1).min(args.len())..], lines_only)));
            }
            t => out.push(track_text(t)),
        }
    }
    out.join(" ")
}

/// The value of one grid longhand in the usual words, if it is one.
fn long_text(name: &str, v: &[&Tok]) -> Option<String> {
    declaration(name, v, &mut Vec::new())?;
    Some(match name {
        "grid-template-columns" | "grid-template-rows" => list_text(v.iter().copied(), is_word(v[0], "subgrid")),
        "grid-auto-columns" | "grid-auto-rows" => v.iter().map(|t| track_text(t)).collect::<Vec<_>>().join(" "),
        "grid-template-areas" if is_word(v[0], "none") => "none".to_string(),
        "grid-template-areas" => {
            let row = |t: &&Tok| if let Tok::Str(s) = t { cells(s).map(|c| format!("\"{}\"", c.iter().map(|n| n.unwrap_or(".")).collect::<Vec<_>>().join(" "))) } else { None };
            v.iter().filter_map(row).collect::<Vec<_>>().join(" ")
        }
        "grid-auto-flow" => match flow(v)? {
            (false, false) => "row",
            (false, true) => "dense",
            (true, false) => "column",
            (true, true) => "column dense",
        }
        .to_string(),
        _ => crate::computed::line(&line(v)?),
    })
}

/// The longhands of a grid shorthand.
pub fn longhands(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "grid" => &WHOLE,
        "grid-template" => &WHOLE[..3],
        "grid-row" => &["grid-row-start", "grid-row-end"],
        "grid-column" => &["grid-column-start", "grid-column-end"],
        "grid-area" => &["grid-row-start", "grid-column-start", "grid-row-end", "grid-column-end"],
        _ => return None,
    })
}

/// The longhands a shorthand sets, each with its value as text.
pub fn expand(name: &str, v: &[&Tok]) -> Option<Vec<(&'static str, String)>> {
    let parts = longhands(name)?;
    let values: Vec<Vec<Tok>> = match name {
        "grid" => all(v)?.into(),
        "grid-template" => whole(v)?.into(),
        _ => {
            let given: Vec<Vec<Tok>> = slashes(v).into_iter().map(|p| p.iter().map(|t| (*t).clone()).collect()).collect();
            if given.len() > parts.len() {
                return None;
            }
            // 8.4: a line left out is the same name as the one across from it, or "auto".
            let like = |i: usize| match &given.get(i).or(given.get(if i == 3 && given.len() > 1 { 1 } else { 0 })).unwrap_or(&given[0])[..] {
                [Tok::Ident(k)] if i >= given.len() && reserved(k) => vec![Tok::Ident("auto".into())],
                l @ [Tok::Ident(_)] => l.to_vec(),
                l if i < given.len() => l.to_vec(),
                _ => vec![Tok::Ident("auto".into())],
            };
            (0..parts.len()).map(like).collect()
        }
    };
    parts.iter().zip(values).map(|(p, v)| Some((*p, long_text(p, &v.iter().collect::<Vec<_>>())?))).collect()
}

/// The shortest value of a shorthand that gives its longhands these values, if there is one.
pub fn together(name: &str, v: &[String]) -> Option<String> {
    let none = |s: &str| s == "none";
    match name {
        "grid-template" => {
            let [rows, cols, areas] = v else { return None };
            if none(areas) {
                return Some(if none(rows) && none(cols) { "none".to_string() } else { format!("{rows} / {cols}") });
            }
            if none(rows) || rows.contains("repeat(") || cols.contains("repeat(") || cols.starts_with("subgrid") {
                return None;
            }
            let strings: Vec<&str> = areas.split("\" \"").map(|s| s.trim_matches('"')).collect();
            let (mut out, mut next) = (Vec::new(), strings.iter());
            for t in tokenize(rows).iter().filter(|t| !matches!(t, Tok::Ws)) {
                match t {
                    Tok::Square(n) => out.push(names_text(n)),
                    t => {
                        out.push(format!("\"{}\"", next.next()?));
                        out.extend(Some(track_text(t)).filter(|t| t != "auto"));
                    }
                }
            }
            if next.next().is_some() {
                return None;
            }
            Some(format!("{}{}", out.join(" "), if none(cols) { String::new() } else { format!(" / {cols}") }))
        }
        "grid" => {
            let [rows, cols, areas, auto_rows, auto_cols, flow] = v else { return None };
            if auto_rows == "auto" && auto_cols == "auto" && flow == "row" {
                return together("grid-template", &v[..3]);
            }
            let (column, dense) = (flow.starts_with("column"), flow.ends_with("dense"));
            let (given, other, made, unmade) = if column { (rows, cols, auto_cols, auto_rows) } else { (cols, rows, auto_rows, auto_cols) };
            if !none(areas) || !none(other) || unmade != "auto" {
                return None;
            }
            let side = format!("auto-flow{}{}", if dense { " dense" } else { "" }, if made == "auto" { String::new() } else { format!(" {made}") });
            Some(if column { format!("{given} / {side}") } else { format!("{side} / {given}") })
        }
        "grid-row" | "grid-column" | "grid-area" => {
            // An end goes without saying if it is what would be taken for it.
            let plain = |s: &str| !s.contains(' ') && !s.starts_with(|c: char| c.is_ascii_digit() || c == '-' && s[1..].starts_with(|c: char| c.is_ascii_digit())) && s != "auto";
            let said = |i: usize, like: usize| v[i] == if plain(&v[like]) { v[like].as_str() } else { "auto" };
            let mut n = v.len();
            if n == 4 && said(3, 1) {
                n = 3;
                if said(2, 0) {
                    n = if said(1, 0) { 1 } else { 2 };
                }
            } else if n == 2 && said(1, 0) {
                n = 1;
            }
            Some(v[..n].join(" / "))
        }
        _ => None,
    }
}

/// The value of any grid property in the usual words: `None` if it is not one of them, or says nothing that it takes.
pub fn written(name: &str, v: &[&Tok]) -> Option<String> {
    if !name.starts_with("grid") || name.ends_with("gap") || v.is_empty() {
        return None;
    }
    match expand(name, v) {
        Some(parts) => together(name, &parts.into_iter().map(|p| p.1).collect::<Vec<_>>()),
        None => long_text(name, v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::tokenize;

    fn values(s: &str) -> Vec<Tok> {
        tokenize(s).into_iter().filter(|t| !matches!(t, Tok::Ws)).collect()
    }

    fn bound_text(b: &Bound<Len>) -> String {
        let len = |l: &Len| match l {
            Len::Px(v) => format!("{v}px"),
            Len::Pct(v) => format!("{v}%"),
            Len::Em(v) => format!("{v}em"),
            other => format!("{other:?}"),
        };
        match b {
            Bound::Len(l) => len(l),
            Bound::Fr(n) => format!("{n}fr"),
            Bound::Auto => "auto".into(),
            Bound::Min => "min".into(),
            Bound::Max => "max".into(),
            Bound::Fit(l) => format!("fit({})", len(l)),
        }
    }

    fn tracks_text(t: &[Track<Len>]) -> String {
        t.iter().map(|t| if t.min == t.max { bound_text(&t.max) } else { format!("{}..{}", bound_text(&t.min), bound_text(&t.max)) }).collect::<Vec<_>>().join(" ")
    }

    fn names_text(n: &[(Rc<str>, usize)]) -> String {
        n.iter().map(|(n, i)| format!("{n}@{i}")).collect::<Vec<_>>().join(" ")
    }

    /// A track list as its tracks, then its line names with their lines.
    fn list(s: &str) -> Option<(String, String)> {
        let v = values(s);
        let t = template(&v.iter().collect::<Vec<_>>())?;
        Some((tracks_text(&t.tracks), names_text(&t.names)))
    }

    fn tracks(s: &str) -> Option<String> {
        list(s).map(|l| l.0)
    }

    #[test]
    fn track_lists() {
        assert_eq!(tracks("100px 1fr auto").as_deref(), Some("100px auto..1fr auto"));
        assert_eq!(tracks("10% 2em min-content max-content 2.5FR").as_deref(), Some("10% 2em min max auto..2.5fr"));
        assert_eq!(tracks("minmax(10px, 1fr) minmax(auto, 50%) minmax(min-content, max-content)").as_deref(), Some("10px..1fr auto..50% min..max"));
        assert_eq!(tracks("fit-content(100px) fit-content(50%)").as_deref(), Some("auto..fit(100px) auto..fit(50%)"));
        assert_eq!(tracks("calc(10px + 5px) 0").as_deref(), Some("15px 0px"));
        assert_eq!(tracks("none").as_deref(), Some(""));
        // A flexible share cannot be the least a track may be, and sizes are not negative.
        for bad in ["", "minmax(1fr, 2fr)", "minmax(10px)", "minmax(10px, 20px, 30px)", "fit-content()", "fit-content(1fr)", "-10px", "10px red", "10", "10px, 20px", "'a'"] {
            assert_eq!(tracks(bad), None, "{bad}");
        }
    }

    #[test]
    fn lines_have_names() {
        assert_eq!(list("[a] 1fr [b c] 2fr [d]"), Some(("auto..1fr auto..2fr".into(), "a@0 b@1 c@1 d@2".into())));
        assert_eq!(list("[] 10px [full-start] 10px"), Some(("10px 10px".into(), "full-start@1".into())));
        assert_eq!(list("10px [a] [b] 20px"), None);
    }

    #[test]
    fn tracks_are_repeated() {
        assert_eq!(tracks("repeat(3, 10px)").as_deref(), Some("10px 10px 10px"));
        assert_eq!(tracks("5px repeat(2, 10px 1fr) 5px").as_deref(), Some("5px 10px auto..1fr 10px auto..1fr 5px"));
        assert_eq!(list("repeat(2, [x] 10px 20px [y])"), Some(("10px 20px 10px 20px".into(), "x@0 y@2 x@2 y@4".into())));
        assert_eq!(list("[a] repeat(2, [b] 10px) [c]"), Some(("10px 10px".into(), "a@0 b@0 b@1 c@2".into())));
        assert_eq!(tracks("repeat( 1 , minmax(0, 1fr) )").as_deref(), Some("0px..1fr"));
        for bad in ["repeat(0, 10px)", "repeat(-1, 10px)", "repeat(1.5, 10px)", "repeat(2)", "repeat(2,)", "repeat(2, [a])", "repeat(, 10px)", "repeat(two, 10px)", "repeat(2, repeat(2, 10px))"] {
            assert_eq!(tracks(bad), None, "{bad}");
        }
        // As many as fit: kept apart from the tracks that are certain, with where it goes among them.
        let v = values("10px repeat(auto-fill, [col] minmax(100px, 1fr) 20px) 30px");
        let t = template(&v.iter().collect::<Vec<_>>()).unwrap();
        let r = t.repeat.as_ref().unwrap();
        assert_eq!((tracks_text(&t.tracks), r.at, tracks_text(&r.tracks), names_text(&r.names), r.fit), ("10px 30px".into(), 1, "100px..1fr 20px".into(), "col@0".into(), false));
        let v = values("repeat(AUTO-FIT, 50px)");
        assert!(template(&v.iter().collect::<Vec<_>>()).unwrap().repeat.unwrap().fit);
        // Only one such can be in a list.
        assert_eq!(tracks("repeat(auto-fill, 10px) repeat(auto-fit, 10px)"), None);
        // A grid inside a grid may take its tracks from it, with names of its own for the lines.
        let v = values("subgrid [a] [b c]");
        let t = template(&v.iter().collect::<Vec<_>>()).unwrap();
        assert_eq!((t.subgrid, t.tracks.len(), names_text(&t.names)), (true, 0, "a@0 b@1 c@1".into()));
    }

    #[test]
    fn areas_are_rectangles_of_cells() {
        let a = areas(["head head side", "main main side", ". foot foot"].into_iter()).unwrap();
        assert_eq!((a.rows, a.cols), (3, 3));
        let of = |n: &str| a.list.iter().find(|(name, _)| &**name == n).map(|(_, b)| *b);
        // First column, end column, first row, end row.
        assert_eq!(of("head"), Some([0, 2, 0, 1]));
        assert_eq!(of("side"), Some([2, 3, 0, 2]));
        assert_eq!(of("main"), Some([0, 2, 1, 2]));
        assert_eq!(of("foot"), Some([1, 3, 2, 3]));
        assert_eq!(of("."), None);
        assert_eq!(a.list.len(), 4);
        let a = areas(["  a   ...  b  "].into_iter()).unwrap();
        assert_eq!((a.rows, a.cols, a.list.len()), (1, 3, 2));
        // Not a rectangle, not all of a length, or nothing at all.
        assert_eq!(areas(["a b", "b a"].into_iter()), None);
        assert_eq!(areas(["a a", "a ."].into_iter()), None);
        assert_eq!(areas(["a . a"].into_iter()), None);
        assert_eq!(areas(["a a", "b"].into_iter()), None);
        assert_eq!(areas(["a", ""].into_iter()), None);
        assert_eq!(areas(std::iter::empty()), None);
    }

    fn place(s: &str) -> Option<GridLine> {
        let v = values(s);
        line(&v.iter().collect::<Vec<_>>())
    }

    #[test]
    fn where_an_item_begins_and_ends() {
        use GridLine::*;
        let n = |s: &str| -> Rc<str> { Rc::from(s) };
        assert_eq!(place("auto"), Some(Auto));
        assert_eq!(place("2"), Some(Line(2)));
        assert_eq!(place("-1"), Some(Line(-1)));
        assert_eq!(place("span 3"), Some(Span(3)));
        assert_eq!(place("3 span"), Some(Span(3)));
        assert_eq!(place("side"), Some(Area(n("side"))));
        assert_eq!(place("side 2"), Some(Named(n("side"), 2)));
        assert_eq!(place("2 side"), Some(Named(n("side"), 2)));
        assert_eq!(place("-2 side"), Some(Named(n("side"), -2)));
        assert_eq!(place("span side"), Some(Until(n("side"), 1)));
        assert_eq!(place("span 2 side"), Some(Until(n("side"), 2)));
        for bad in ["side span 2", "", "0", "1.5", "span", "span 0", "span -1", "2 3", "side other", "2px", "span -1 side"] {
            assert_eq!(place(bad), None, "{bad}");
        }
    }

    /// What a declaration sets, each as "Property: value" in debug form.
    fn sets(name: &str, value: &str) -> Option<Vec<String>> {
        let v = values(value);
        let mut out = Vec::new();
        declaration(name, &v.iter().collect::<Vec<_>>(), &mut out)?;
        Some(out.iter().map(|(p, v)| match v {
            Val::GridLine(l) => format!("{p:?}: {l:?}"),
            Val::GridTemplate(t) => format!("{p:?}: [{}]", tracks_text(&t.tracks)),
            Val::GridTracks(t) => format!("{p:?}: [{}]", tracks_text(t)),
            Val::GridAreas(a) => format!("{p:?}: {}", a.as_ref().map_or("none".into(), |a| format!("{}x{} {}", a.cols, a.rows, a.list.iter().map(|l| &*l.0).collect::<Vec<_>>().join(" ")))),
            Val::GridFlow(column, dense) => format!("{p:?}: {}{}", if *column { "column" } else { "row" }, if *dense { " dense" } else { "" }),
            other => format!("{p:?}: {other:?}"),
        }).collect())
    }

    #[test]
    fn shorthands_for_placing() {
        let s = |name: &str, value: &str| sets(name, value).map(|v| v.join("; "));
        assert_eq!(s("grid-column", "1 / 3").as_deref(), Some("GridColumnStart: Line(1); GridColumnEnd: Line(3)"));
        assert_eq!(s("grid-row", "2 / span 2").as_deref(), Some("GridRowStart: Line(2); GridRowEnd: Span(2)"));
        // An end left out is automatic, unless the start is a name, which then names both.
        assert_eq!(s("grid-column", "2").as_deref(), Some("GridColumnStart: Line(2); GridColumnEnd: Auto"));
        assert_eq!(s("grid-column", "side").as_deref(), Some("GridColumnStart: Area(\"side\"); GridColumnEnd: Area(\"side\")"));
        assert_eq!(s("grid-column", "1 / 2 / 3"), None);
        assert_eq!(s("grid-column", "1 /"), None);
        assert_eq!(s("grid-row-start", "span 2").as_deref(), Some("GridRowStart: Span(2)"));
        assert_eq!(s("grid-column-end", "-1").as_deref(), Some("GridColumnEnd: Line(-1)"));
        // Row start, column start, row end, column end.
        assert_eq!(s("grid-area", "1 / 2 / 3 / 4").as_deref(), Some("GridRowStart: Line(1); GridColumnStart: Line(2); GridRowEnd: Line(3); GridColumnEnd: Line(4)"));
        assert_eq!(s("grid-area", "head").as_deref(), Some("GridRowStart: Area(\"head\"); GridColumnStart: Area(\"head\"); GridRowEnd: Area(\"head\"); GridColumnEnd: Area(\"head\")"));
        assert_eq!(s("grid-area", "1 / side").as_deref(), Some("GridRowStart: Line(1); GridColumnStart: Area(\"side\"); GridRowEnd: Auto; GridColumnEnd: Area(\"side\")"));
        assert_eq!(s("grid-area", "1 / 2 / 3").as_deref(), Some("GridRowStart: Line(1); GridColumnStart: Line(2); GridRowEnd: Line(3); GridColumnEnd: Auto"));
        assert_eq!(s("grid-area", "1 / 2 / 3 / 4 / 5"), None);
        assert_eq!(s("grid-auto-flow", "row").as_deref(), Some("GridAutoFlow: row"));
        assert_eq!(s("grid-auto-flow", "COLUMN dense").as_deref(), Some("GridAutoFlow: column dense"));
        assert_eq!(s("grid-auto-flow", "dense").as_deref(), Some("GridAutoFlow: row dense"));
        assert_eq!(s("grid-auto-flow", "dense column").as_deref(), Some("GridAutoFlow: column dense"));
        for bad in ["row column", "dense dense", "sideways", "", "row 1"] {
            assert_eq!(s("grid-auto-flow", bad), None, "{bad}");
        }
        assert_eq!(s("grid-auto-rows", "10px minmax(20px, 1fr)").as_deref(), Some("GridAutoRows: [10px 20px..1fr]"));
        assert_eq!(s("grid-auto-columns", ""), None);
        assert_eq!(s("grid-template-areas", "'a b' 'c d'").as_deref(), Some("GridTemplateAreas: 2x2 a b c d"));
        assert_eq!(s("grid-template-areas", "none").as_deref(), Some("GridTemplateAreas: none"));
        assert_eq!(s("grid-template-areas", "'a b' c"), None);
        assert_eq!(s("grid-template-areas", "'a b' 'c'"), None);
        assert_eq!(s("grid-nonsense", "1"), None);
    }

    #[test]
    fn shorthands_for_the_whole_grid() {
        let s = |name: &str, value: &str| sets(name, value).map(|v| v.join("; "));
        assert_eq!(s("grid-template", "100px auto / 1fr 2fr").as_deref(), Some("GridTemplateRows: [100px auto]; GridTemplateColumns: [auto..1fr auto..2fr]; GridTemplateAreas: none"));
        assert_eq!(s("grid-template", "none").as_deref(), Some("GridTemplateRows: []; GridTemplateColumns: []; GridTemplateAreas: none"));
        // Each row of areas may be followed by its height.
        assert_eq!(s("grid-template", "'a b' 40px 'c d' / 1fr 2fr").as_deref(), Some("GridTemplateRows: [40px auto]; GridTemplateColumns: [auto..1fr auto..2fr]; GridTemplateAreas: 2x2 a b c d"));
        assert_eq!(s("grid-template", "[top] 'a' [mid] 'b' 10px [end]").as_deref(), Some("GridTemplateRows: [auto 10px]; GridTemplateColumns: []; GridTemplateAreas: 1x2 a b"));
        for bad in ["100px", "100px / 1fr / 2fr", "40px 'a'", "'a' / 1fr / 1fr", "'a b' 'c'", ""] {
            assert_eq!(s("grid-template", bad), None, "{bad}");
        }
        // `grid` is the template, with tracks made as needed back to automatic...
        assert_eq!(s("grid", "100px / 1fr").as_deref(), Some("GridTemplateRows: [100px]; GridTemplateColumns: [auto..1fr]; GridTemplateAreas: none; GridAutoRows: [auto]; GridAutoColumns: [auto]; GridAutoFlow: row"));
        // ...or one side given and the other growing, by rows or by columns.
        assert_eq!(s("grid", "auto-flow / 1fr 1fr").as_deref(), Some("GridTemplateRows: []; GridTemplateColumns: [auto..1fr auto..1fr]; GridTemplateAreas: none; GridAutoRows: [auto]; GridAutoColumns: [auto]; GridAutoFlow: row"));
        assert_eq!(s("grid", "auto-flow dense 50px / 1fr").as_deref(), Some("GridTemplateRows: []; GridTemplateColumns: [auto..1fr]; GridTemplateAreas: none; GridAutoRows: [50px]; GridAutoColumns: [auto]; GridAutoFlow: row dense"));
        assert_eq!(s("grid", "100px / auto-flow 20px 30px").as_deref(), Some("GridTemplateRows: [100px]; GridTemplateColumns: []; GridTemplateAreas: none; GridAutoRows: [auto]; GridAutoColumns: [20px 30px]; GridAutoFlow: column"));
        assert_eq!(s("grid", "auto-flow"), None);
        assert_eq!(s("grid", "auto-flow / auto-flow"), None);
    }
}
