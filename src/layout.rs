//! Box tree construction and layout: block formatting with margin
//! collapsing, floats, inline formatting (line boxes), tables, and
//! relative / absolute / fixed positioning.

#[path = "flex.rs"]
mod flex;
#[path = "grid.rs"]
mod grid;
pub use grid::{shown_tracks, Tracks};
#[path = "table.rs"]
mod table;

use crate::css::*;
use crate::dom::{Dom, NodeData, NodeId};
use crate::font::Fonts;
use crate::style::*;
use crate::map::HashMap;
use std::rc::Rc;

pub struct Image {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// Half-size copies, made the first time the image is drawn much smaller than it is.
    mips: std::cell::OnceCell<Vec<Image>>,
    /// Image pixels per CSS pixel: above 1 for vector images drawn larger than their own size.
    pub density: f32,
    /// Drawn from an <svg> element in the page, which has no size of its own to insist on.
    pub inline_svg: bool,
    /// A drawing that does not say what shape it has: it does not keep one when it is made wider.
    pub shapeless: bool,
    /// May scripts see its pixels? Not those of pictures from elsewhere.
    pub open: bool,
    /// Sent with word that there is no such thing: an `<img>` shows it all the same, an `<object>` does not.
    pub refused: bool,
    /// What a moving picture shows after this, its first frame.
    pub film: Option<Film>,
}

/// The frames of a moving picture.
pub struct Film {
    /// Each frame, with the time it ends at in milliseconds from the start.
    pub frames: Vec<(f64, Image)>,
    /// How many times it plays: none is for ever.
    pub plays: Option<u32>,
}

impl Image {
    pub fn new(w: u32, h: u32, rgba: Vec<u8>) -> Image {
        Image { w, h, rgba, mips: std::cell::OnceCell::new(), density: 1.0, inline_svg: false, shapeless: false, open: true, refused: false, film: None }
    }

    /// Where a moving picture is at a time: how far into a run, and whether it has stopped.
    fn reel(&self, now: f64) -> Option<(&Film, f64, bool)> {
        let film = self.film.as_ref()?;
        let whole = film.frames.last()?.0;
        if whole <= 0.0 {
            return None;
        }
        match film.plays {
            Some(n) if now >= whole * n as f64 => Some((film, whole, true)),
            _ => Some((film, now.max(0.0) % whole, false)),
        }
    }

    /// The frame to draw at a time, in milliseconds since the page began.
    pub fn shown(&self, now: f64) -> &Image {
        match self.reel(now) {
            Some((film, _, true)) => &film.frames.last().unwrap().1,
            Some((film, t, _)) => film.frames.iter().find(|f| f.0 > t).map_or(self, |f| &f.1),
            None => self,
        }
    }

    /// When the frame shown at a time gives way to the next, if it ever does.
    pub fn changes(&self, now: f64) -> Option<f64> {
        let (film, t, false) = self.reel(now)? else { return None };
        let end = film.frames.iter().find(|f| f.0 > t)?.0;
        Some(now.max(0.0) + end - t)
    }

    /// The image's own size in CSS pixels.
    pub fn natural(&self) -> (f32, f32) {
        (self.w as f32 / self.density, self.h as f32 / self.density)
    }

    fn halve(&self) -> Image {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        let at = |x: u32, y: u32, k: usize| self.rgba[((y.min(self.h - 1) * self.w + x.min(self.w - 1)) * 4) as usize + k] as u32;
        for y in 0..h {
            for x in 0..w {
                // Average premultiplied, so transparent pixels do not darken edges.
                let mut sum = [0u32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let a = at(x * 2 + dx, y * 2 + dy, 3);
                    for (k, s) in sum.iter_mut().enumerate().take(3) {
                        *s += at(x * 2 + dx, y * 2 + dy, k) * a;
                    }
                    sum[3] += a;
                }
                for s in sum.iter().take(3) {
                    out.push(if sum[3] == 0 { 0 } else { (s / sum[3]) as u8 });
                }
                out.push((sum[3] / 4) as u8);
            }
        }
        Image::new(w, h, out)
    }

    /// The image, or the smallest half-size copy that still has at least `w` by `h` pixels.
    pub fn for_size(&self, w: f32, h: f32) -> &Image {
        if self.w as f32 <= w * 2.0 || self.h as f32 <= h * 2.0 || self.w < 4 || self.h < 4 {
            return self;
        }
        let mips = self.mips.get_or_init(|| {
            let mut list = vec![self.halve()];
            while list.last().is_some_and(|m| m.w > 8 && m.h > 8) && list.len() < 8 {
                let next = list.last().unwrap().halve();
                list.push(next);
            }
            list
        });
        let mut best = self;
        for m in mips {
            if (m.w as f32) < w || (m.h as f32) < h {
                break;
            }
            best = m;
        }
        best
    }
}

#[derive(Clone)]
pub enum Replaced {
    Image(Option<Rc<Image>>),
    /// A canvas and its size; what is on it is looked up when it is painted.
    Canvas(NodeId, f32, f32),
    Checkbox(bool),
    Radio(bool),
    /// A slider, and how far along it stands (0 to 1).
    /// How far along it stands, and the marks a list of values makes on it.
    Range(f32, Vec<f32>),
    /// A colour well.
    Color(Color),
    Empty,
}

/// The picture on the button that opens the picker of a field: a calendar, or else a clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opener {
    pub calendar: bool,
    /// The Tab key has come as far as the button.
    pub ring: bool,
}

/// How much of a field of a date its button takes up.
pub const OPENER: f32 = 22.0;

/// How much of a closed list its arrow takes up.
pub const ARROW: f32 = 16.0;

#[derive(Clone)]
pub enum Kind {
    Block,
    Inline,
    Text(String),
    Br,
    Replaced(Replaced),
}

#[derive(Clone)]
pub enum FragKind {
    Text { text: String, font: usize },
    /// A piece of an inline box; flags say whether its left/right edges are on this line.
    Box { left: bool, right: bool },
    Atomic(Box<LBox>),
}

#[derive(Clone)]
pub struct Frag {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub style: Rc<Style>,
    pub node: Option<NodeId>,
    pub kind: FragKind,
    asc: f32,
    desc: f32,
    shift: f32,
    /// Font ascent used to place the content area on the baseline.
    font_asc: f32,
    valign: VAlignC,
    /// The innermost positioned inline box that it is in, or is a piece of.
    inside: Option<Rc<Inside>>,
}

/// An inline box that is positioned: it moves what is in it, and places absolute boxes.
pub struct Inside {
    style: Rc<Style>,
    around: Option<Rc<Inside>>,
}

impl Inside {
    /// How far relative offsets move what is in it, in a block so wide and high.
    fn moved(&self, w: f32, h: f32) -> (f32, f32) {
        let own = if self.style.position == Position::Relative { relative(&self.style, w, h) } else { (0.0, 0.0) };
        let out = self.around.as_ref().map_or((0.0, 0.0), |a| a.moved(w, h));
        (own.0 + out.0, own.1 + out.1)
    }
}

/// CSS 2, 9.4.3: how far a relatively positioned box is moved.
fn relative(st: &Style, w: f32, h: f32) -> (f32, f32) {
    let along = |first: Size, last: Size, all: f32| match (first, last) {
        (a, _) if !a.is_auto() => a.or0(all),
        (_, z) if !z.is_auto() => -z.or0(all),
        _ => 0.0,
    };
    (along(st.offset[3], st.offset[1], w), along(st.offset[0], st.offset[2], h))
}

/// The caret and the selected stretches of a text field.
#[derive(Clone, Default)]
pub struct Field {
    /// Left, top and height.
    pub caret: (f32, f32, f32),
    pub selected: Vec<(f32, f32, f32, f32)>,
    /// What an input method is putting together, and whether that is the part being converted.
    pub composed: Vec<((f32, f32, f32, f32), bool)>,
    /// It wants no caret to show.
    pub bare: bool,
    /// Where its list belongs, if not at the caret.
    pub spot: Option<(f32, f32, f32)>,
}

/// A place in a text field where the caret can stand: before character `at`.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub at: usize,
    pub x: f32,
    pub y: f32,
    pub h: f32,
}

/// Where the caret can stand in a text field that shows `text`.
pub(crate) fn spots(b: &LBox, text: &str, fonts: &mut Fonts) -> Vec<Spot> {
    let text: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    for (i, l) in b.lines.iter().enumerate() {
        if i > 0 && text.get(at) == Some(&'\n') {
            at += 1;
        }
        let mut any = false;
        for f in &l.frags {
            let FragKind::Text { text: shown, font } = &f.kind else { continue };
            any = true;
            let mut x = f.x;
            let wide = fonts.widths(*font, f.style.font_size, f.style.letter_spacing, shown);
            for ((c, w), first) in shown.chars().zip(wide).zip(crate::emoji::firsts(shown)) {
                // Characters the layout left out (a space at the end of a line) take no room.
                let mut skip = at;
                while skip < text.len() && text[skip] != c && text[skip] != '\n' {
                    skip += 1;
                }
                if text.get(skip) == Some(&c) {
                    at = skip;
                }
                // There is no place for the caret within an emoji of several characters.
                if first {
                    out.push(Spot { at: at.min(text.len()), x, y: f.y, h: f.h });
                }
                x += w;
                at = (at + 1).min(text.len());
            }
            out.push(Spot { at, x, y: f.y, h: f.h });
        }
        if !any {
            out.push(Spot { at, x: b.x, y: l.y, h: l.h });
        }
    }
    let h = b.style.font_size * 1.2;
    let last = out.last().copied().unwrap_or(Spot { at: 0, x: b.x, y: b.y, h });
    if text.last() == Some(&'\n') && last.at < text.len() {
        out.push(Spot { at: text.len(), x: b.x, y: last.y + last.h, h: last.h });
    }
    if text.is_empty() {
        // The placeholder is not text one can stand in.
        out = vec![Spot { at: 0, x: b.x, ..last }];
        if let Some(l) = b.lines.first() {
            if let Some(f) = l.frags.first() {
                (out[0].y, out[0].h) = (f.y, f.h);
            }
        }
    }
    out
}

/// Where characters `from` to `to` of a text node show, one rectangle for each stretch of a line.
/// With `from` and `to` equal, the place a caret there would have.
pub fn text_rects(root: &LBox, node: NodeId, text: &str, from: usize, to: usize, fonts: &mut Fonts) -> Vec<(f32, f32, f32, f32)> {
    fn frags<'a>(b: &'a LBox, node: NodeId, out: &mut Vec<&'a Frag>) {
        for f in b.lines.iter().flat_map(|l| &l.frags) {
            match &f.kind {
                FragKind::Atomic(a) => frags(a, node, out),
                FragKind::Text { .. } if f.node == Some(node) => out.push(f),
                _ => {}
            }
        }
        b.children.iter().for_each(|c| frags(c, node, out));
    }
    let mut mine = Vec::new();
    frags(root, node, &mut mine);
    let text: Vec<char> = text.chars().collect();
    let same = |a: char, b: char| a == b || (a.is_whitespace() && b.is_whitespace()) || a.to_lowercase().eq(b.to_lowercase());
    let mut out = Vec::new();
    let mut at = 0;
    for f in mine {
        let FragKind::Text { text: shown, font } = &f.kind else { continue };
        let mut x = f.x;
        let mut span: Option<(f32, f32)> = None;
        for (c, w) in shown.chars().zip(fonts.widths(*font, f.style.font_size, f.style.letter_spacing, shown)) {
            // White space that the layout left out takes no room.
            let mut skip = at;
            while skip < text.len() && !same(text[skip], c) {
                skip += 1;
            }
            if skip < text.len() {
                at = skip;
            }
            let next = x + w;
            if at >= from && at < to {
                span = Some((span.map_or(x, |s| s.0), next));
            } else if from == to && at == from && out.is_empty() {
                out.push((x, f.y, x, f.y + f.h));
            }
            x = next;
            at += 1;
        }
        if let Some((a, b)) = span {
            out.push((a, f.y, b, f.y + f.h));
        } else if from == to && at == from && out.is_empty() {
            out.push((x, f.y, x, f.y + f.h));
        }
    }
    out
}

/// The used width and height of an element's box, as its `box-sizing` counts them.
pub fn used_size(root: &LBox, node: NodeId) -> Option<(f32, f32)> {
    let b = box_of(root, node)?;
    if matches!(b.kind, Kind::Inline) {
        return None;
    }
    if b.style.border_box {
        let r = b.frame();
        return Some((r.2 - r.0, r.3 - r.1));
    }
    Some((b.w, b.h))
}

/// The box of an element.
pub fn box_of(root: &LBox, node: NodeId) -> Option<&LBox> {
    fn find(b: &LBox, node: NodeId) -> Option<&LBox> {
        if b.node == Some(node) && !matches!(b.kind, Kind::Text(_)) {
            return Some(b);
        }
        let atoms = b.lines.iter().flat_map(|l| &l.frags).filter_map(|f| if let FragKind::Atomic(a) = &f.kind { Some(&**a) } else { None });
        b.children.iter().chain(atoms).find_map(|c| find(c, node))
    }
    find(root, node)
}

/// Does a form control have the border it gets when a page says nothing about it?
fn left_alone(st: &Style) -> bool {
    use crate::css::BorderStyle::{Inset, Outset};
    let grey = Some(if st.dark() { Color::rgb(133, 133, 133) } else { Color::rgb(118, 118, 118) });
    !st.bare && st.border_width == [2.0; 4] && (st.border_style == [Inset; 4] || st.border_style == [Outset; 4]) && st.border_color == [grey; 4] && st.radius == [Size::Px(0.0); 4]
}

/// Give boxes new styles that do not change the layout. `swap` maps old styles, by address, to new
/// ones; `nodes` has the new styles by element, for boxes whose style was derived from it.
pub fn restyle(root: &mut LBox, swap: &HashMap<*const Style, Rc<Style>>, nodes: &HashMap<NodeId, Rc<Style>>) {
    fn one(b: &mut LBox, swap: &HashMap<*const Style, Rc<Style>>, nodes: &HashMap<NodeId, Rc<Style>>, warped: &mut bool) {
        let derived = |st: &mut Rc<Style>, node: Option<NodeId>, text: bool| -> bool {
            if let Some(new) = swap.get(&Rc::as_ptr(st)) {
                *st = new.clone();
                return true;
            }
            let Some(new) = node.and_then(|n| nodes.get(&n)) else { return false };
            let mut c = (**st).clone();
            (c.color, c.visibility, c.pointer_events, c.cursor) = (new.color, new.visibility, new.pointer_events, new.cursor);
            c.text_shadow = new.text_shadow.clone();
            (c.user_select, c.selection) = (new.user_select, new.selection.clone());
            (c.text_decoration, c.decos, c.rare_down) = (new.text_decoration, new.decos.clone(), new.rare_down.clone());
            if !text {
                (c.fx, c.bg, c.box_shadow, c.outline) = (new.fx.clone(), new.bg.clone(), new.box_shadow.clone(), new.outline);
                (c.background_color, c.opacity, c.z_index) = (new.background_color, new.opacity, new.z_index);
                (c.rare, c.stacks, c.holds) = (new.rare.clone(), new.stacks, new.holds);
                if !left_alone(new) {
                    (c.border_color, c.border_style, c.radius, c.radius_down) = (new.border_color, new.border_style, new.radius, new.radius_down.clone());
                }
            }
            *st = Rc::new(c);
            true
        };
        let text = matches!(b.kind, Kind::Text(_));
        let changed = derived(&mut b.style, b.node, text);
        if changed && b.item && b.style.lifted != b.style.z_index.is_some() {
            let mut c = (*b.style).clone();
            c.lifted = !c.lifted;
            b.style = Rc::new(c);
        }
        if changed && b.style.anim.any() && !text {
            let bb = b.border_box();
            b.matrix = b.style.fx.moves().then(|| Box::new(crate::effects::around(&b.style.fx.matrix(bb.2 - bb.0, bb.3 - bb.1), bb.0, bb.1)));
        }
        *warped |= b.matrix.is_some();
        for l in &mut b.lines {
            for f in &mut l.frags {
                match &mut f.kind {
                    FragKind::Atomic(a) => {
                        one(a, swap, nodes, warped);
                        f.style = a.style.clone();
                    }
                    k => {
                        let text = matches!(k, FragKind::Text { .. });
                        derived(&mut f.style, f.node, text);
                    }
                }
            }
        }
        for c in &mut b.children {
            one(c, swap, nodes, warped);
        }
    }
    let mut warped = false;
    one(root, swap, nodes, &mut warped);
    root.warped |= warped;
}

/// The laid-out box of an element.
pub(crate) fn box_mut(b: &mut LBox, node: NodeId) -> Option<&mut LBox> {
    if b.node == Some(node) && !matches!(b.kind, Kind::Text(_)) {
        return Some(b);
    }
    let atoms = b.lines.iter_mut().flat_map(|l| &mut l.frags).filter_map(|f| if let FragKind::Atomic(a) = &mut f.kind { Some(&mut **a) } else { None });
    b.children.iter_mut().chain(atoms).find_map(|c| box_mut(c, node))
}

/// Put the caret and selection into a text field, scrolling its text so that the caret shows.
pub fn place_caret(root: &mut LBox, node: NodeId, text: &str, caret: usize, anchor: usize, scroll: &mut (f32, f32), fonts: &mut Fonts) {
    let Some(b) = box_mut(root, node) else { return };
    let all = spots(b, text, fonts);
    let find = |at: usize| all.iter().rev().find(|s| s.at <= at).or(all.first()).copied();
    let Some(c) = find(caret) else { return };
    let end = all.iter().map(|s| s.x).fold(b.x, f32::max);
    let bottom = all.iter().map(|s| s.y + s.h).fold(b.y, f32::max);
    // Keep the caret in view, and no empty space after the text.
    scroll.0 = scroll.0.min((end + 1.0 - b.x - b.w).max(0.0)).min(c.x - b.x).max(c.x + 1.0 - b.x - b.w).max(0.0);
    scroll.1 = scroll.1.min((bottom - b.y - b.h).max(0.0)).min(c.y - b.y).max(c.y + c.h - b.y - b.h).max(0.0);
    if c.h > b.h {
        scroll.1 = 0.0;
    }
    let (dx, dy) = *scroll;
    let mut field = Field { caret: (c.x - dx, c.y - dy, c.h), ..Field::default() };
    let (from, to) = (caret.min(anchor), caret.max(anchor));
    if from != to {
        for w in all.windows(2) {
            if w[0].at >= from && w[1].at <= to && w[0].y == w[1].y && w[1].x > w[0].x {
                field.selected.push((w[0].x - dx, w[0].y - dy, w[1].x - dx, w[0].y + w[0].h - dy));
            }
        }
    }
    for l in &mut b.lines {
        l.y -= dy;
        for f in &mut l.frags {
            f.x -= dx;
            f.y -= dy;
        }
        l.baseline -= dy;
    }
    b.field = Some(Box::new(field));
}

/// The place in a text field nearest to a point of the document.
pub fn caret_at(root: &mut LBox, node: NodeId, text: &str, x: f32, y: f32, fonts: &mut Fonts) -> Option<usize> {
    let b = box_mut(root, node)?;
    let all = spots(b, text, fonts);
    let row = |s: &Spot| if y < s.y { s.y - y } else { (y - s.y - s.h).max(0.0) };
    all.iter().min_by(|a, b| (row(a), (a.x - x).abs()).partial_cmp(&(row(b), (b.x - x).abs())).unwrap_or(std::cmp::Ordering::Equal)).map(|s| s.at)
}

/// The place one line above or below another.
pub fn caret_line(root: &mut LBox, node: NodeId, text: &str, at: usize, down: bool, fonts: &mut Fonts) -> Option<usize> {
    let b = box_mut(root, node)?;
    let all = spots(b, text, fonts);
    let now = *all.iter().rev().find(|s| s.at <= at)?;
    let other = all.iter().filter(|s| if down { s.y > now.y + 1.0 } else { s.y < now.y - 1.0 });
    other.min_by(|a, b| ((a.y - now.y).abs(), (a.x - now.x).abs()).partial_cmp(&((b.y - now.y).abs(), (b.x - now.x).abs())).unwrap_or(std::cmp::Ordering::Equal)).map(|s| s.at)
}

#[derive(Clone)]
pub struct Line {
    pub frags: Vec<Frag>,
    /// It ends within a word: there was no space where it was broken.
    pub cut: bool,
    pub y: f32,
    pub h: f32,
    pub baseline: f32,
}

#[derive(Clone)]
pub struct LBox {
    pub style: Rc<Style>,
    pub node: Option<NodeId>,
    pub kind: Kind,
    pub children: Vec<LBox>,
    /// Content box, in document coordinates.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Used margin / padding / border: top, right, bottom, left.
    pub m: [f32; 4],
    pub p: [f32; 4],
    pub b: [f32; 4],
    pub lines: Vec<Line>,
    pub marker: Option<String>,
    /// What `::marker` says of the marker, if anything.
    pub marker_style: Option<Rc<Style>>,
    /// What `::first-line` says of the first line of the text in here, if anything.
    pub first_line: Option<Rc<Style>>,
    pub baseline: Option<f32>,
    /// Of a flex container: the baseline of its last line.
    last_baseline: Option<f32>,
    mb: (f32, f32),
    static_pos: (f32, f32),
    /// How a box placed absolutely in a flex or grid container is held to its static position.
    anchor: flex::Anchor,
    /// Tells a box from all others, and is the same for copies of it.
    id: u32,
    forced_h: Option<f32>,
    /// `forced_h` is the height it gets, but not one that shares of it can be taken of.
    loose: bool,
    /// Its height follows from its content: nobody can take shares of it.
    follows: bool,
    /// Lay it out as tall as its content is, whatever the style says of its height.
    natural: bool,
    /// The style's width, and height, are what this browser gives the control, not the page.
    own_size: (bool, bool),
    /// For a sticky box: how far it can go, and how far it is moved.
    pub pin: Option<Box<crate::scroll::Pin>>,
    /// Of a box out of the flow: the innermost positioned inline box that it is in.
    inside: Option<Rc<Inside>>,
    /// Of the root of a page with such boxes: how far the window is scrolled.
    pub window: Option<crate::scroll::Window>,
    /// Of a box that clips what is in it: how far that reaches, and how far it is scrolled.
    pub port: Option<crate::scroll::Port>,
    /// A transform other than a plain move: maps where the box was laid out to where it shows.
    pub matrix: Option<Box<crate::effects::Matrix>>,
    /// The caret and selection, if this is the text field being typed into.
    pub field: Option<Box<Field>>,
    /// Set on the root box when any box has a `matrix`.
    warped: bool,
    /// True when the used height comes from the content (auto, or a percentage of an auto height).
    auto_h: bool,
    colspan: usize,
    rowspan: usize,
    /// Set for tables only.
    pub table: Option<Box<table::Table>>,
    /// A flex or grid item: it is sized and placed by its container.
    item: bool,
    /// A form control whose line stands in the middle of its height.
    middle: bool,
    /// A closed list: an arrow shows at its end.
    pub arrow: bool,
    /// The button of a field of a date, at its end.
    pub opener: Option<Opener>,
    /// Of a grid container: how wide its columns and how tall its rows came out.
    pub tracks: Option<Box<Tracks>>,
    /// Of a grid container that absolutely positioned boxes are placed against: its lines.
    held: Option<Rc<grid::Held>>,
    /// Of a box with columns: where the middle of each gap between two of them is.
    pub rules: Vec<f32>,
}

thread_local! {
    static NEXT_ID: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn next_id() -> u32 {
    NEXT_ID.with(|n| n.replace(n.get().wrapping_add(1)))
}

impl LBox {
    /// Tells a layout from any other.
    pub fn stamp(&self) -> u32 {
        self.id
    }
    fn new(style: Rc<Style>, node: Option<NodeId>, kind: Kind) -> LBox {
        LBox {
            style,
            node,
            kind,
            children: Vec::new(),
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            m: [0.0; 4],
            p: [0.0; 4],
            b: [0.0; 4],
            lines: Vec::new(),
            marker: None,
            marker_style: None,
            first_line: None,
            field: None,
            baseline: None,
            last_baseline: None,
            mb: (0.0, 0.0),
            static_pos: (0.0, 0.0),
            anchor: flex::Anchor::default(),
            id: next_id(),
            forced_h: None,
            loose: false, follows: false,
            natural: false,
            own_size: (false, false),
            window: None,
            pin: None,
            inside: None,
            port: None,
            matrix: None,
            warped: false,
            auto_h: true,
            colspan: 1,
            table: None,
            rowspan: 1,
            item: false,
            middle: false,
            arrow: false,
            opener: None,
            tracks: None,
            held: None,
            rules: Vec::new(),
        }
    }
    /// Is it an item of a flex or grid container?
    pub fn item(&self) -> bool {
        self.item
    }
    fn is_flex(&self) -> bool {
        matches!(self.style.display, Display::Flex | Display::InlineFlex) && matches!(self.kind, Kind::Block)
    }
    fn is_grid(&self) -> bool {
        matches!(self.style.display, Display::Grid | Display::InlineGrid) && matches!(self.kind, Kind::Block)
    }
    /// The height the box takes up, margins included.
    fn outer_h(&self) -> f32 {
        self.h + self.p[0] + self.p[2] + self.b[0] + self.b[2] + self.m[0] + self.m[2]
    }
    fn outer_w(&self) -> f32 {
        self.w + self.hextra() + self.m[1] + self.m[3]
    }
    /// Border box as (x0, y0, x1, y1).
    pub fn border_box(&self) -> (f32, f32, f32, f32) {
        (
            self.x - self.p[3] - self.b[3],
            self.y - self.p[0] - self.b[0],
            self.x + self.w + self.p[1] + self.b[1],
            self.y + self.h + self.p[2] + self.b[2],
        )
    }
    pub fn padding_box(&self) -> (f32, f32, f32, f32) {
        (self.x - self.p[3], self.y - self.p[0], self.x + self.w + self.p[1], self.y + self.h + self.p[2])
    }
    /// The box its background and border are drawn for: a table's captions are outside it.
    pub fn frame(&self) -> (f32, f32, f32, f32) {
        let r = self.border_box();
        self.table.as_ref().map_or(r, |t| (r.0, r.1 + t.above, r.2, r.3 - t.below))
    }
    fn hextra(&self) -> f32 {
        self.p[1] + self.p[3] + self.b[1] + self.b[3]
    }
    fn is_replaced(&self) -> bool {
        matches!(self.kind, Kind::Replaced(_))
    }
    fn is_table(&self) -> bool {
        matches!(self.style.display, Display::Table | Display::InlineTable) && matches!(self.kind, Kind::Block)
    }
    fn out_of_flow(&self) -> bool {
        // Text and line breaks share their parent's style but are never out of flow themselves.
        !matches!(self.kind, Kind::Text(_) | Kind::Br) && (self.style.is_abs() || self.style.float != Float::None)
    }
    fn block_level(&self) -> bool {
        match self.kind {
            Kind::Text(_) | Kind::Br | Kind::Inline => false,
            _ => self.item || !matches!(self.style.display, Display::Inline | Display::InlineBlock | Display::InlineTable | Display::InlineFlex | Display::InlineGrid),
        }
    }
    fn inline_content(&self) -> bool {
        !self.children.is_empty() && self.children.iter().all(|c| c.out_of_flow() || !c.block_level())
            && self.children.iter().any(|c| !c.out_of_flow())
    }
    fn bfc_root(&self) -> bool {
        let s = &self.style;
        s.float != Float::None
            || s.flow_root
            || s.holds && (s.contains("layout") || s.contains("paint"))
            || s.is_abs()
            || s.overflow != Overflow::Visible
            || s.columns != (None, None)
            || self.item
            || matches!(
                s.display,
                Display::InlineBlock | Display::TableCell | Display::TableCaption | Display::Table | Display::InlineTable
                    | Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid
            )
            || self.node == Some(usize::MAX)
    }
}

// ───────────────────────────── box tree ─────────────────────────────

pub struct Builder<'a> {
    pub dom: &'a Dom,
    pub styles: &'a StyleTree,
    pub images: &'a HashMap<NodeId, Rc<Image>>,
    /// The pictures that styles ask for, by address as written.
    pub pictures: &'a HashMap<String, Option<Rc<Image>>>,
    /// For text in drawings.
    pub fonts: std::cell::RefCell<&'a mut Fonts>,
    /// The counters of the elements built so far.
    pub counters: std::cell::RefCell<Counters>,
}

/// The CSS counters in scope where the builder stands, and how deep it is in quotations.
#[derive(Default)]
pub struct Counters {
    /// By name, innermost last: the element whose children the counter belongs to, and its number.
    live: HashMap<String, Vec<(NodeId, i32)>>,
    /// The counters made so far, to be forgotten when the element they belong to is left.
    made: Vec<(NodeId, String)>,
    /// The elements being built, outermost first.
    path: Vec<NodeId>,
    quotes: usize,
}

impl Counters {
    /// A counter that starts at `v`. One made by an earlier sibling starts again; otherwise this is a new, inner one.
    fn reset(&mut self, scope: NodeId, name: &str, v: i32) {
        let stack = self.live.entry(name.to_string()).or_default();
        match stack.last_mut() {
            Some(top) if top.0 == scope => top.1 = v,
            _ => {
                stack.push((scope, v));
                self.made.push((scope, name.to_string()));
            }
        }
    }

    /// Add to the innermost counter of the name, or set it. With none in scope, one is made here.
    fn change(&mut self, scope: NodeId, name: &str, v: i32, add: bool) {
        if self.live.get(name).is_none_or(|s| s.is_empty()) {
            self.reset(scope, name, 0);
        }
        if let Some(top) = self.live.get_mut(name).and_then(|s| s.last_mut()) {
            top.1 = if add { top.1.saturating_add(v) } else { v };
        }
    }

    /// One of `counter-reset`, `counter-increment` and `counter-set` of a style, in that order.
    fn apply(&mut self, scope: NodeId, st: &Style, which: usize) {
        for (name, v) in st.counters[which].as_deref().unwrap_or(&[]) {
            match which {
                0 => self.reset(scope, name, *v),
                _ => self.change(scope, name, *v, which == 1),
            }
        }
    }

    fn leave(&mut self, node: NodeId) {
        self.path.pop();
        while self.made.last().is_some_and(|m| m.0 == node) {
            let (_, name) = self.made.pop().unwrap();
            if let Some(s) = self.live.get_mut(&name) {
                s.pop();
            }
        }
    }

    fn top(&self, name: &str) -> i32 {
        self.live.get(name).and_then(|s| s.last()).map_or(0, |c| c.1)
    }
}

/// A counter's number the way a list style writes it.
pub fn numeral(n: i32, t: ListType) -> String {
    let u = n.max(0) as usize;
    match t {
        ListType::None => String::new(),
        ListType::Disc => "\u{2022}".into(),
        ListType::Circle => "\u{25E6}".into(),
        ListType::Square => "\u{25AA}".into(),
        ListType::LowerAlpha if n > 0 => alpha(u, false),
        ListType::UpperAlpha if n > 0 => alpha(u, true),
        ListType::LowerRoman if (1..4000).contains(&n) => roman(u, false),
        ListType::UpperRoman if (1..4000).contains(&n) => roman(u, true),
        ListType::LowerGreek if n > 0 => {
            const LETTERS: [char; 24] =
                ['α', 'β', 'γ', 'δ', 'ε', 'ζ', 'η', 'θ', 'ι', 'κ', 'λ', 'μ', 'ν', 'ξ', 'ο', 'π', 'ρ', 'σ', 'τ', 'υ', 'φ', 'χ', 'ψ', 'ω'];
            let (mut u, mut s) = (u, Vec::new());
            while u > 0 {
                u -= 1;
                s.push(LETTERS[u % 24]);
                u /= 24;
            }
            s.iter().rev().collect()
        }
        ListType::DecimalLeadingZero if (-9..10).contains(&n) => format!("{}{:02}", if n < 0 { "-" } else { "" }, n.abs()),
        _ => n.to_string(),
    }
}

fn table_part(d: Display) -> bool {
    matches!(
        d,
        Display::TableRow | Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup | Display::TableCell | Display::TableCaption
    )
}

fn roman(mut n: usize, upper: bool) -> String {
    const T: [(usize, &str); 13] =
        [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
    let mut s = String::new();
    for (v, r) in T {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    if upper { s.to_uppercase() } else { s }
}

fn alpha(mut n: usize, upper: bool) -> String {
    let mut s = Vec::new();
    while n > 0 {
        n -= 1;
        s.push((if upper { b'A' } else { b'a' }) + (n % 26) as u8);
        n /= 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

impl<'a> Builder<'a> {
    pub fn build_root(&self) -> Option<LBox> {
        self.build_root_of(Dom::ROOT)
    }

    /// Build the box tree of the document rooted at `doc` (the page, or a frame's document).
    pub fn build_root_of(&self, doc: NodeId) -> Option<LBox> {
        let html = self.dom.nodes[doc].children.iter().copied().find(|&c| self.dom.element(c).is_some())?;
        let mut v = self.build(html);
        let mut root = v.pop()?;
        // The margins of what is in the root element stay in it (CSS 2.2, 8.3.1).
        if root.style.display == Display::Block {
            root.style = self.with_style(&root.style, |s| s.flow_root = true);
        }
        // Mark the root so it establishes the initial block formatting context.
        let mut holder = LBox::new(Rc::new(Style { display: Display::Block, ..Style::initial() }), Some(usize::MAX), Kind::Block);
        std::mem::swap(&mut holder, &mut root);
        root.children.push(holder);
        Some(root)
    }

    /// Build the boxes of what is inside an element as a document of their own: the content of a
    /// `<foreignObject>`, which the drawing around it lays out in the room it has for it.
    pub fn build_inside(&self, node: NodeId, st: &Style) -> LBox {
        let mut b = LBox::new(Rc::new(Style { display: Display::Block, ..Style::inherit(st) }), None, Kind::Block);
        for &c in self.dom.shown(node).iter() {
            b.children.extend(self.build(c));
        }
        self.fixup(&mut b);
        // Two boxes around it stand where a page has its root element and its body, so that no
        // background in the content is taken for the page's own and spread over everything.
        let plain = Rc::new(Style { display: Display::Block, ..Style::initial() });
        let mut body = LBox::new(plain.clone(), None, Kind::Block);
        body.children.push(b);
        let mut root = LBox::new(plain, Some(usize::MAX), Kind::Block);
        root.children.push(body);
        root
    }

    fn with_style(&self, st: &Rc<Style>, f: impl FnOnce(&mut Style)) -> Rc<Style> {
        let mut s = (**st).clone();
        f(&mut s);
        Rc::new(s)
    }

    /// The style a form control is drawn with. One whose border the page left alone gets a thin,
    /// rounded one in the room of the inset border it is said to have.
    fn dressed(&self, st: &Rc<Style>) -> Rc<Style> {
        if !left_alone(st) {
            return st.clone();
        }
        self.with_style(st, |s| {
            s.border_width = [1.0; 4];
            s.border_style = [crate::css::BorderStyle::Solid; 4];
            s.radius = [Size::Px(3.0); 4];
            for p in &mut s.padding {
                if let Size::Px(v) = p {
                    *v += 1.0;
                }
            }
        })
    }

    /// The boxes of an option, or of a group of them with its name, in a list that shows them.
    fn choices(&self, node: NodeId) -> Vec<LBox> {
        let dom = self.dom;
        let Some(st) = self.styles.styles[node].clone().filter(|s| s.display != Display::None) else { return Vec::new() };
        let mut b = LBox::new(st.clone(), Some(node), Kind::Block);
        match dom.tag(node) {
            "option" => {
                if crate::forms::selected(dom, node) {
                    b.style = self.with_style(&st, |s| (s.background_color, s.color) = (Color::rgb(206, 206, 206), Color::rgb(16, 16, 16)));
                }
                let label = crate::forms::label(dom, node);
                b.children.push(self.text_box(&Rc::new(Style::inherit(&b.style)), Some(node), if label.is_empty() { "\u{A0}" } else { &label }));
            }
            "optgroup" => {
                let mut name = LBox::new(self.with_style(&Rc::new(Style::inherit(&st)), |s| {
                    s.display = Display::Block;
                    s.white_space = WhiteSpace::Nowrap;
                    s.min_height = Size::Px(s.font_size * 1.2);
                    s.padding = [Size::Px(0.0), Size::Px(2.0), Size::Px(1.0), Size::Px(2.0)];
                }), None, Kind::Block);
                let label = dom.element(node).and_then(|e| e.attr("label")).unwrap_or("");
                name.children.push(self.text_box(&Rc::new(Style::inherit(&name.style)), Some(node), if label.is_empty() { "\u{A0}" } else { label }));
                b.children.push(name);
                b.children.extend(dom.nodes[node].children.iter().flat_map(|&c| self.choices(c)));
            }
            _ => return Vec::new(),
        }
        vec![b]
    }

    /// How wide the widest of these boxes of `choices` is.
    fn widest(&self, boxes: &[LBox]) -> f32 {
        boxes.iter().map(|b| match &b.kind {
            Kind::Text(t) => {
                let st = &b.style;
                let mut fonts = self.fonts.borrow_mut();
                let font = fonts.resolve_as(&st.font_family, st.font_weight, st.italic, &st.look, false, st.font_size);
                fonts.widths(font, st.font_size, st.letter_spacing, &transform(t, st.text_transform)).iter().sum()
            }
            _ => self.widest(&b.children) + b.style.padding[1].or0(0.0) + b.style.padding[3].or0(0.0),
        }).fold(0.0, f32::max)
    }

    /// Is `overflow` on this element about the window? That of the root is, and that of the body if the root has none.
    fn windowed(&self, node: NodeId) -> bool {
        let dom = self.dom;
        let Some(up) = dom.nodes[node].parent else { return false };
        if dom.tag(node) == "html" {
            return dom.element(up).is_none();
        }
        dom.tag(up) == "html" && dom.nodes[up].parent.is_some_and(|p| dom.element(p).is_none()) && self.styles.styles[up].as_ref().is_some_and(|s| s.overflow == Overflow::Visible)
    }

    /// What a control's own line of text inherits: it stays one line.
    fn with_white(&self, st: &Style) -> Style {
        let mut s = Style::inherit(st);
        s.white_space = crate::css::WhiteSpace::Nowrap;
        s
    }

    /// The style of the hint in an empty field: grey, unless `::placeholder` says otherwise.
    fn placeholder(&self, node: NodeId, st: &Style) -> Style {
        match self.styles.more.get(&(node, PseudoEl::Placeholder)) {
            Some(own) => Style::inherit(own),
            None => {
                let mut s = Style::inherit(st);
                s.color = Color::rgb(117, 117, 117);
                s
            }
        }
    }

    fn text_box(&self, style: &Rc<Style>, node: Option<NodeId>, text: &str) -> LBox {
        // Text inherits; it must not carry its parent's box properties.
        LBox::new(style.clone(), node, Kind::Text(text.to_string()))
    }

    /// Count what an element counts, on the way in. True if it must be left again.
    fn enter(&self, node: NodeId) -> bool {
        let Some(e) = self.dom.element(node) else { return false };
        let Some(st) = self.styles.styles[node].as_ref().filter(|st| st.display != Display::None) else { return false };
        let mut c = self.counters.borrow_mut();
        let scope = c.path.last().copied().unwrap_or(usize::MAX);
        let named = |which: usize| st.counters[which].as_deref().is_some_and(|l| l.iter().any(|(n, _)| n == "list-item"));
        let number = |name: &str| e.attr(name).and_then(|s| s.trim().parse::<i32>().ok());
        let reversed = |n: NodeId| self.dom.element(n).is_some_and(|p| p.tag == "ol" && p.attr("reversed").is_some());
        // Lists count their items without being asked to.
        if e.ns.is_none() && matches!(e.tag.as_str(), "ol" | "ul" | "menu" | "dir") && !named(0) {
            let first = if reversed(node) {
                let items = self.dom.nodes[node].children.iter().filter(|&&k| self.dom.tag(k) == "li").count() as i32;
                number("start").unwrap_or(items).saturating_add(1)
            } else {
                number("start").unwrap_or(1).saturating_sub(1)
            };
            c.reset(scope, "list-item", first);
        }
        c.apply(scope, st, 0);
        if st.display == Display::ListItem && !named(1) {
            match number("value").filter(|_| e.tag == "li") {
                Some(v) => c.change(scope, "list-item", v, false),
                None => c.change(scope, "list-item", if scope != usize::MAX && reversed(scope) { -1 } else { 1 }, true),
            }
        }
        c.apply(scope, st, 1);
        c.apply(scope, st, 2);
        c.path.push(node);
        true
    }

    /// The text that generated content stands for, where the builder is now.
    fn content_text(&self, node: NodeId, st: &Style, items: &[ContentItem]) -> String {
        let mut text = String::new();
        let mut c = self.counters.borrow_mut();
        for item in items {
            match item {
                ContentItem::Str(s) => text.push_str(s),
                ContentItem::Attr(a) => text.push_str(self.dom.element(node).and_then(|e| e.attr(a)).unwrap_or("")),
                ContentItem::Counter(name, ty) => text.push_str(&numeral(c.top(name), *ty)),
                ContentItem::Counters(name, between, ty) => match c.live.get(name).filter(|s| !s.is_empty()) {
                    Some(all) => text.push_str(&all.iter().map(|k| numeral(k.1, *ty)).collect::<Vec<_>>().join(between)),
                    None => text.push_str(&numeral(0, *ty)),
                },
                // Quotations inside quotations get the next marks; past the last pair, the last one goes on.
                ContentItem::Quote(open, shown) => {
                    if !*open {
                        // A closing mark with no quotation open shows nothing.
                        if c.quotes == 0 {
                            continue;
                        }
                        c.quotes -= 1;
                    }
                    if *shown {
                        match st.quotes.as_deref() {
                            None => text.push(match (c.quotes == 0, *open) {
                                (true, true) => '\u{201C}',
                                (true, false) => '\u{201D}',
                                (false, true) => '\u{2018}',
                                (false, false) => '\u{2019}',
                            }),
                            Some(pairs) => {
                                if let Some((a, b)) = pairs.get(c.quotes).or(pairs.last()) {
                                    text.push_str(if *open { a } else { b });
                                }
                            }
                        }
                    }
                    if *open {
                        c.quotes += 1;
                    }
                }
                ContentItem::Image(_) => {}
            }
        }
        text
    }

    /// The marker of a list item, the builder having just entered it, and the style `::marker` gives it.
    fn marker_text(&self, node: NodeId, st: &Style) -> Option<(String, Option<Rc<Style>>)> {
        let own = self.styles.more.get(&(node, PseudoEl::Marker)).cloned();
        if let Some(items) = own.as_ref().and_then(|m| m.content.clone()) {
            return Some((self.content_text(node, own.as_deref().unwrap_or(st), &items), own));
        }
        if let Some(text) = st.word(crate::css::Prop::ListMark).strip_prefix('"') {
            return Some((text.to_string(), own));
        }
        let n = self.counters.borrow().top("list-item");
        Some((match st.list_style_type {
            ListType::None => return None,
            t @ (ListType::Disc | ListType::Circle | ListType::Square) => numeral(n, t),
            t => format!("{}.", numeral(n, t)),
        }, own))
    }

    fn build(&self, node: NodeId) -> Vec<LBox> {
        let entered = self.enter(node);
        let out = self.build_in(node);
        if entered {
            self.counters.borrow_mut().leave(node);
        }
        out
    }

    fn build_in(&self, node: NodeId) -> Vec<LBox> {
        let dom = self.dom;
        match &dom.nodes[node].data {
            NodeData::Text(t) => {
                let parent = dom.shown_in(node).unwrap_or(Dom::ROOT);
                match &self.styles.styles[parent] {
                    Some(st) => vec![self.text_box(st, Some(node), t)],
                    None => Vec::new(),
                }
            }
            NodeData::Element(e) => {
                let Some(st) = self.styles.styles[node].clone() else { return Vec::new() };
                if st.display == Display::None {
                    return Vec::new();
                }
                // Only what is HTML, and drawings, is more than its style says.
                let tag = match e.ns.as_deref() {
                    None => e.tag.as_str(),
                    Some(crate::html::SVG_NS) if e.tag == "svg" => "svg",
                    Some(_) => "",
                };
                let st = match tag {
                    "input" | "button" | "textarea" => self.dressed(&st),
                    // What the page does not hold, the window scrolls to: these do not cut it off.
                    "html" | "body" if st.overflow != Overflow::Visible && self.windowed(node) => self.with_style(&st, |s| s.set_overflow(Overflow::Visible)),
                    _ => st,
                };
                let mut b = match tag {
                    "br" => return vec![LBox::new(st, crate::editing::mode(dom, node).map(|_| node), Kind::Br)],
                    "wbr" => return vec![LBox::new(st, Some(node), Kind::Text(BREAK.to_string()))],
                    "img" => LBox::new(st, Some(node), Kind::Replaced(Replaced::Image(self.images.get(&node).cloned()))),
                    "object" if self.images.get(&node).is_some_and(|i| !i.refused) => {
                        LBox::new(st, Some(node), Kind::Replaced(Replaced::Image(self.images.get(&node).cloned())))
                    }
                    "object" if dom.frames.iter().any(|(d, &el)| el == node && dom.held.contains(d)) => LBox::new(st, Some(node), Kind::Replaced(Replaced::Empty)),
                    "svg" => {
                        // Drawn at the size the style gives it, else at its own.
                        let (nw, nh) = if dom.nodes[node].parent.is_some_and(|p| dom.xml.contains_key(&p)) {
                            // A drawing that is a document of its own has the whole window, where it does not say how much it wants.
                            let (vw, vh) = crate::css::media_viewport();
                            crate::svg::size_in(e, vw, vh)
                        } else {
                            crate::svg::natural_size(e)
                        };
                        // With proportions and no size it is as wide as the block it is in (SVG 2, 8.7).
                        let filling = st.width.is_auto() && st.height.is_auto() && e.attr("width").is_none() && e.attr("height").is_none() && crate::svg::view_box(e).is_some()
                            && !matches!(st.position, Position::Absolute | Position::Fixed)
                            && std::iter::successors(dom.up(node), |&p| dom.up(p)).map_while(|p| self.styles.styles[p].as_ref()).find(|p| p.display != Display::Inline)
                                .is_some_and(|p| matches!(p.display, Display::Block | Display::Flex | Display::Grid) && p.float == Float::None && !matches!(p.position, Position::Absolute | Position::Fixed));
                        let pads = if st.border_box { 0.0 } else { st.padding[1].or0(0.0) + st.padding[3].or0(0.0) };
                        let st = if filling { self.with_style(&st, |s| s.width = if pads > 0.0 { Size::Calc(-pads, 100.0) } else { Size::Pct(100.0) }) } else { st };
                        let (w, h) = match (st.width, st.height) {
                            (Size::Px(w), Size::Px(h)) => (w, h),
                            (Size::Px(w), _) if crate::svg::shapeless(e) => (w, nh),
                            (_, Size::Px(h)) if crate::svg::shapeless(e) => (nw, h),
                            (Size::Px(w), _) => (w, w * nh / nw),
                            (_, Size::Px(h)) => (h * nw / nh, h),
                            _ => (nw, nh),
                        };
                        match crate::svg::render_node(dom, self.styles, &mut self.fonts.borrow_mut(), node, w, h, self.images) {
                            Some(mut img) => {
                                if (w, h) != (nw, nh) && !(matches!(st.width, Size::Px(_)) && matches!(st.height, Size::Px(_))) {
                                    // Its own size still decides the layout when the style leaves it open.
                                    let mut copy = Image::new(img.w, img.h, img.rgba.clone());
                                    copy.inline_svg = true;
                                    copy.shapeless = img.shapeless;
                                    copy.density = img.w as f32 / nw.max(0.01);
                                    img = Rc::new(copy);
                                }
                                LBox::new(st, Some(node), Kind::Replaced(Replaced::Image(Some(img))))
                            }
                            None => LBox::new(st, Some(node), Kind::Replaced(Replaced::Image(None))),
                        }
                    }
                    "canvas" => {
                        let size = |name: &str, or: f32| e.attr(name).and_then(|v| v.trim().parse::<u32>().ok()).map_or(or, |v| v as f32);
                        // A canvas of the PDF viewer shows a page of a document, drawn when it is painted.
                        if let Some(what) = e.attr("data-swish-pdf") {
                            crate::pdf::view::place(node, what);
                        }
                        LBox::new(st, Some(node), Kind::Replaced(Replaced::Canvas(node, size("width", 300.0), size("height", 150.0))))
                    }
                    "iframe" | "video" | "embed" => LBox::new(st, Some(node), Kind::Replaced(Replaced::Empty)),
                    // An <object> that holds a PDF is a frame for the viewer, as an <embed> is: unless none came.
                    "object" if crate::pdf::view::object(e.attr("type"), e.attr("data")) && !dom.frames.values().any(|&el| el == node) => LBox::new(st, Some(node), Kind::Replaced(Replaced::Empty)),
                    "input" if !(st.bare && matches!(crate::forms::input_type(e).as_str(), "checkbox" | "radio")) => {
                        let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
                        match ty.as_str() {
                            "hidden" => return Vec::new(),
                            "checkbox" => LBox::new(st, Some(node), Kind::Replaced(Replaced::Checkbox(e.checked.unwrap_or(e.attr("checked").is_some())))),
                            "radio" => LBox::new(st, Some(node), Kind::Replaced(Replaced::Radio(e.checked.unwrap_or(e.attr("checked").is_some())))),
                            "image" => LBox::new(st, Some(node), Kind::Replaced(Replaced::Image(self.images.get(&node).cloned()))),
                            "range" => LBox::new(st, Some(node), Kind::Replaced(Replaced::Range(crate::forms::along(dom, node), crate::forms::marks(dom, node)))),
                            "color" => {
                                let c = u32::from_str_radix(crate::forms::value(dom, node).trim_start_matches('#'), 16).unwrap_or(0);
                                LBox::new(st, Some(node), Kind::Replaced(Replaced::Color(Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8))))
                            }
                            "file" => {
                                let sized = if st.width.is_auto() { self.with_style(&st, |s| s.width = Size::Px((s.font_size * 19.0).round())) } else { st.clone() };
                                let mut b = LBox::new(self.with_style(&sized, |s| s.set_overflow(Overflow::Hidden)), Some(node), Kind::Block);
                                b.own_size.0 = st.width.is_auto();
                                let plain = Rc::new(Style::inherit(&st));
                                let many = e.attr("multiple").is_some();
                                let mut button = LBox::new(self.with_style(&plain, |s| {
                                    s.display = Display::InlineBlock;
                                    s.background_color = if s.dark() { Color::rgb(107, 107, 107) } else { Color::rgb(239, 239, 239) };
                                    s.border_width = [1.0; 4];
                                    s.border_style = [crate::css::BorderStyle::Solid; 4];
                                    s.border_color = [Some(Color::rgb(118, 118, 118)); 4];
                                    s.radius = [Size::Px(3.0); 4];
                                    s.padding = [Size::Px(1.0), Size::Px(6.0), Size::Px(1.0), Size::Px(6.0)];
                                    s.margin[1] = Size::Px(4.0);
                                }), None, Kind::Block);
                                button.children.push(self.text_box(&plain, Some(node), if many { "Choose Files" } else { "Choose File" }));
                                b.children.push(button);
                                b.children.push(self.text_box(&plain, Some(node), &crate::files::shown(dom, node)));
                                b
                            }
                            _ if crate::dates::is_date(&ty) => {
                                let sized = if st.width.is_auto() {
                                    let mut fonts = self.fonts.borrow_mut();
                                    let font = fonts.resolve(&st.font_family, st.font_weight, st.italic);
                                    let wide = crate::dates::widest(dom, node).iter().map(|t| fonts.measure(font, st.font_size, t)).fold(0.0, f32::max);
                                    drop(fonts);
                                    self.with_style(&st, |s| (s.width, s.border_box) = (Size::Px((wide + 14.0).ceil() + OPENER), false))
                                } else {
                                    st.clone()
                                };
                                let mut b = LBox::new(self.with_style(&sized, |s| s.set_overflow(Overflow::Hidden)), Some(node), Kind::Block);
                                b.own_size.0 = st.width.is_auto();
                                let (text, parts) = crate::dates::shown(dom, node);
                                b.children.push(self.text_box(&Rc::new(Style::inherit(&st)), Some(node), &text));
                                b.middle = true;
                                b.opener = (!st.bare).then(|| Opener { calendar: ty != "time", ring: dom.ui.focus == Some(node) && dom.ui.ring && dom.ui.part >= parts.len() });
                                b
                            }
                            "submit" | "button" | "reset" => {
                                let label = e.attr("value").map(|s| s.to_string()).unwrap_or_else(|| match ty.as_str() {
                                    "submit" => "Submit".into(),
                                    "reset" => "Reset".into(),
                                    _ => String::new(),
                                });
                                let mut b = LBox::new(st.clone(), Some(node), Kind::Block);
                                let inner = Rc::new(Style::inherit(&st));
                                b.children.push(self.text_box(&inner, Some(node), if label.is_empty() { "\u{A0}" } else { &label }));
                                b.middle = true;
                                b
                            }
                            _ => {
                                let size: f32 = e.attr("size").and_then(|s| s.parse().ok()).unwrap_or(20.0);
                                let sized = if st.width.is_auto() {
                                    // So many letters of common width, and room for one wide one unless all are alike.
                                    let mut fonts = self.fonts.borrow_mut();
                                    let font = fonts.resolve(&st.font_family, st.font_weight, st.italic);
                                    let (x, wide) = (fonts.advance(font, st.font_size, 'x').round(), fonts.advance(font, st.font_size, 'W'));
                                    let spare = if (wide - x).abs() < 1.0 { x } else { (st.font_size * 2.15).round() };
                                    drop(fonts);
                                    self.with_style(&st, |s| {
                                        // Its limits are still those of its border box.
                                        let edges = if s.border_box { [1, 3].map(|i| s.bw(i) + s.padding[i].or0(0.0)).iter().sum() } else { 0.0 };
                                        for limit in [&mut s.min_width, &mut s.max_width] {
                                            if let Size::Px(w) = limit {
                                                *w = (*w - edges).max(0.0);
                                            }
                                        }
                                        (s.width, s.border_box) = (Size::Px((size * x + spare).round()), false);
                                    })
                                } else {
                                    st.clone()
                                };
                                let sized = self.with_style(&sized, |s| s.set_overflow(Overflow::Hidden));
                                let mut b = LBox::new(sized, Some(node), Kind::Block);
                                b.own_size.0 = st.width.is_auto();
                                let value = if dom.ui.focus == Some(node) { crate::forms::raw(dom, node) } else { crate::forms::value(dom, node) };
                                let value = Some(value.as_str()).filter(|v| !v.is_empty() && !matches!(ty.as_str(), "range" | "color" | "file"));
                                let mut inner = Style::inherit(&st);
                                let shown = match value {
                                    Some(v) if ty == "password" => "\u{2022}".repeat(v.chars().count()),
                                    Some(v) => v.to_string(),
                                    None => {
                                        inner = self.placeholder(node, &st);
                                        e.attr("placeholder").unwrap_or("").to_string()
                                    }
                                };
                                b.children.push(self.text_box(&Rc::new(inner), Some(node), if shown.is_empty() { "\u{A0}" } else { &shown }));
                                b.middle = true;
                                b
                            }
                        }
                    }
                    "select" if crate::forms::rows(dom, node).is_some() => {
                        // Its options stand in it one below the other.
                        let children: Vec<LBox> = dom.nodes[node].children.iter().flat_map(|&c| self.choices(c)).collect();
                        let sized = self.with_style(&st, |s| {
                            (s.overflow, s.overflow_x, s.overflow_y) = (Overflow::Auto, Overflow::Hidden, Overflow::Auto);
                            s.line_height = LineH::Normal;
                            if s.width.is_auto() {
                                // Room for a bar at the end.
                                let edge = if s.border_box { s.bw(1) + s.bw(3) + s.padding[1].or0(0.0) + s.padding[3].or0(0.0) } else { 0.0 };
                                s.width = Size::Px(self.widest(&children) + edge + 15.0);
                            }
                            if s.height.is_auto() {
                                let edge = if s.border_box { s.bw(0) + s.bw(2) + s.padding[0].or0(0.0) + s.padding[2].or0(0.0) } else { 0.0 };
                                let row = s.font_size * 1.2 + if children.is_empty() { 0.0 } else { 1.0 };
                                s.height = Size::Px(row * crate::forms::rows(dom, node).unwrap_or(1) as f32 + edge);
                            }
                        });
                        let mut b = LBox::new(sized, Some(node), Kind::Block);
                        b.own_size = (st.width.is_auto(), st.height.is_auto());
                        b.children = children;
                        b
                    }
                    "select" => {
                        let chosen = crate::forms::chosen(dom, node);
                        let label = chosen.map(|o| crate::forms::label(dom, o)).unwrap_or_default();
                        let mut inner = self.with_white(&st);
                        inner.line_height = LineH::Normal;
                        let inner = Rc::new(inner);
                        // As wide as the widest of what may be chosen.
                        let mut fonts = self.fonts.borrow_mut();
                        let font = fonts.resolve_as(&inner.font_family, inner.font_weight, inner.italic, &inner.look, false, inner.font_size);
                        let mut wide = 0.0f32;
                        for o in crate::forms::options(dom, node) {
                            let mut text = transform(crate::forms::label(dom, o).trim(), st.text_transform).to_string();
                            if dom.nodes[o].parent.is_some_and(|p| dom.tag(p) == "optgroup") {
                                text.insert_str(0, "    ");
                            }
                            wide = wide.max(fonts.widths(font, st.font_size, st.letter_spacing, &text).iter().sum::<f32>());
                        }
                        drop(fonts);
                        let roomy = self.with_style(&st, |s| {
                            s.line_height = LineH::Normal;
                            if !st.bare {
                                // Room at the end for the arrow.
                                let (start, end) = if s.rtl { (1, 3) } else { (3, 1) };
                                for (side, more) in [(start, 4.0), (end, ARROW), (0, 1.0), (2, 1.0)] {
                                    if let Size::Px(p) = s.padding[side] {
                                        s.padding[side] = Size::Px(p + more);
                                    }
                                }
                            }
                            if s.width.is_auto() {
                                let edge = if s.border_box { s.bw(1) + s.bw(3) + s.padding[1].or0(0.0) + s.padding[3].or0(0.0) } else { 0.0 };
                                s.width = Size::Px(wide.ceil() + edge);
                            }
                        });
                        let mut b = LBox::new(roomy, Some(node), Kind::Block);
                        b.own_size = (st.width.is_auto(), false);
                        b.children.push(self.text_box(&inner, Some(node), if label.trim().is_empty() { "\u{A0}" } else { label.trim() }));
                        b.middle = true;
                        b.arrow = !st.bare;
                        b
                    }
                    "textarea" => {
                        let cols: f32 = e.attr("cols").and_then(|s| s.parse().ok()).unwrap_or(20.0);
                        let rows: f32 = e.attr("rows").and_then(|s| s.parse().ok()).unwrap_or(2.0);
                        let sized = self.with_style(&st, |s| {
                            if s.width.is_auto() {
                                s.width = Size::Px((cols * s.font_size * 0.6).round());
                            }
                            if s.height.is_auto() {
                                s.height = Size::Px((rows * s.font_size * 1.2).round());
                            }
                            s.set_overflow(Overflow::Hidden);
                        });
                        let mut b = LBox::new(sized, Some(node), Kind::Block);
                        b.own_size = (st.width.is_auto(), st.height.is_auto());
                        let value = if dom.ui.focus == Some(node) { crate::forms::raw(dom, node) } else { crate::forms::value(dom, node) };
                        let (inner, shown) = match e.attr("placeholder") {
                            Some(p) if value.is_empty() => (self.placeholder(node, &st), p.to_string()),
                            _ => (Style::inherit(&st), value),
                        };
                        b.children.push(self.text_box(&Rc::new(inner), Some(node), &shown));
                        b
                    }
                    // display: contents — the element has no box; its children stand in its place.
                    _ if st.display == Display::Contents => {
                        let mut out = Vec::new();
                        if let Some(ps) = self.styles.before.get(&node) {
                            out.extend(self.pseudo(node, ps));
                        }
                        for &c in dom.shown(node).iter() {
                            out.extend(self.build(c));
                        }
                        if let Some(ps) = self.styles.after.get(&node) {
                            out.extend(self.pseudo(node, ps));
                        }
                        return out;
                    }
                    _ => {
                        let kind = if st.display == Display::Inline { Kind::Inline } else { Kind::Block };
                        let mut b = LBox::new(st.clone(), Some(node), kind);
                        b.middle = tag == "button" && e.ns.is_none();
                        // Its number is the one it has now, before the lists inside it count.
                        let marker = if st.display == Display::ListItem { self.marker_text(node, &st) } else { None };
                        if let Some(ps) = self.styles.before.get(&node) {
                            b.children.extend(self.pseudo(node, ps));
                        }
                        // A closed <details> shows only its summary.
                        let closed = tag == "details" && e.ns.is_none() && e.attr("open").is_none();
                        // What waits to be looked for takes no room until it is found.
                        let waits = crate::select::until_found(e);
                        let summary = dom.nodes[node].children.iter().copied().find(|&c| dom.tag(c) == "summary");
                        for &c in dom.shown(node).iter() {
                            if waits || closed && Some(c) != summary {
                                continue;
                            }
                            b.children.extend(self.build(c));
                        }
                        if let Some(ps) = self.styles.after.get(&node) {
                            b.children.extend(self.pseudo(node, ps));
                        }
                        // What is edited has room for a line though there is nothing in it.
                        if crate::editing::is_host(dom, node) && crate::editing::is_empty(dom, node) {
                            b.children.push(LBox::new(Rc::new(Style::inherit(&st)), Some(node), Kind::Br));
                        }
                        if let Some((m, own)) = marker {
                            if st.list_style_inside {
                                let inner = Rc::new(Style::inherit(own.as_deref().unwrap_or(&st)));
                                b.children.insert(0, self.text_box(&inner, Some(node), &format!("{m} ")));
                            } else {
                                b.marker = Some(m);
                                b.marker_style = own;
                            }
                        }
                        if matches!(tag, "col" | "colgroup") {
                            b.colspan = e.attr("span").and_then(|s| s.trim().parse().ok()).unwrap_or(1).clamp(1, 1000);
                        }
                        if matches!(tag, "td" | "th") {
                            b.colspan = e.attr("colspan").and_then(|s| s.trim().parse().ok()).unwrap_or(1).clamp(1, 1000);
                            b.rowspan = e.attr("rowspan").and_then(|s| s.trim().parse().ok()).unwrap_or(1).min(65534);
                        }
                        b
                    }
                };
                self.fixup(&mut b);
                if !self.styles.more.is_empty() {
                    if let Some(fl) = self.styles.more.get(&(node, PseudoEl::FirstLetter)) {
                        self.first_letter(&mut b, node, fl);
                    }
                    if let Some(fl) = self.styles.more.get(&(node, PseudoEl::FirstLine)) {
                        Self::first_line(&mut b, fl);
                    }
                }
                vec![b]
            }
            _ => Vec::new(),
        }
    }

    /// Put the first letter of the text in `b` in a box of its own, styled by `::first-letter`.
    /// True once the search is over: the letter is found, or something else comes first.
    fn first_letter(&self, b: &mut LBox, node: NodeId, fl: &Rc<Style>) -> bool {
        // Pseudo 4, 2.1: what lays its content out in other ways has no first line.
        if b.is_flex() || b.is_grid() {
            return true;
        }
        for i in 0..b.children.len() {
            let c = &mut b.children[i];
            if c.out_of_flow() {
                continue;
            }
            match &c.kind {
                Kind::Text(t) if t.trim().is_empty() => continue,
                Kind::Text(t) => {
                    let mark = |ch: char| ch.is_ascii_punctuation() || "\u{201C}\u{201D}\u{2018}\u{2019}\u{AB}\u{BB}\u{2026}\u{2014}\u{2013}\u{BF}\u{A1}".contains(ch);
                    let lead = t.len() - t.trim_start().len();
                    let mut chars = t[lead..].char_indices().peekable();
                    let mut end = lead;
                    while let Some(&(at, ch)) = chars.peek().filter(|p| mark(p.1)) {
                        end = lead + at + ch.len_utf8();
                        chars.next();
                    }
                    if let Some((at, ch)) = chars.next().filter(|p| !p.1.is_whitespace()) {
                        end = lead + at + ch.len_utf8();
                        while let Some(&(at, ch)) = chars.peek().filter(|p| mark(p.1)) {
                            end = lead + at + ch.len_utf8();
                            chars.next();
                        }
                    }
                    if end == lead {
                        return true;
                    }
                    let (before, letter, after) = (t[..lead].to_string(), t[lead..end].to_string(), t[end..].to_string());
                    let (st, text_node) = (c.style.clone(), c.node);
                    let kind = if fl.display == Display::Inline { Kind::Inline } else { Kind::Block };
                    let mut own = LBox::new(fl.clone(), Some(node), kind);
                    own.children.push(self.text_box(&Rc::new(Style::inherit(fl)), text_node, &letter));
                    self.fixup(&mut own);
                    let mut put = Vec::new();
                    if !before.is_empty() {
                        put.push(self.text_box(&st, text_node, &before));
                    }
                    put.push(own);
                    if !after.is_empty() {
                        put.push(self.text_box(&st, text_node, &after));
                    }
                    b.children.splice(i..=i, put);
                    return true;
                }
                Kind::Inline => {
                    if self.first_letter(c, node, fl) {
                        return true;
                    }
                }
                Kind::Block if matches!(c.style.display, Display::Block | Display::ListItem) && c.marker.is_none() => {
                    if self.first_letter(c, node, fl) {
                        return true;
                    }
                }
                _ => return true,
            }
        }
        false
    }

    /// Tell the box whose lines come first in `b` what `::first-line` says.
    fn first_line(b: &mut LBox, fl: &Rc<Style>) {
        if b.is_flex() || b.is_grid() {
            return;
        }
        if b.inline_content() {
            b.first_line.get_or_insert_with(|| fl.clone());
        } else if let Some(c) = b.children.iter_mut().find(|c| !c.out_of_flow()) {
            if matches!(c.kind, Kind::Block) && matches!(c.style.display, Display::Block | Display::ListItem) {
                Self::first_line(c, fl);
            }
        }
    }

    fn pseudo(&self, node: NodeId, ps: &Rc<Style>) -> Vec<LBox> {
        for which in 0..3 {
            self.counters.borrow_mut().apply(node, ps, which);
        }
        let kind = if ps.display == Display::Inline { Kind::Inline } else { Kind::Block };
        let mut b = LBox::new(ps.clone(), Some(node), kind);
        let inner = Rc::new(Style::inherit(ps));
        // Text between pictures goes in boxes of its own.
        for run in ps.content.as_deref().unwrap_or(&[]).chunk_by(|a, b| !matches!(a, ContentItem::Image(_)) && !matches!(b, ContentItem::Image(_))) {
            if let [ContentItem::Image(u)] = run {
                let img = self.pictures.get(u).cloned().flatten();
                b.children.push(LBox::new(inner.clone(), Some(node), Kind::Replaced(Replaced::Image(img))));
                continue;
            }
            let text = self.content_text(node, ps, run);
            if !text.is_empty() {
                b.children.push(self.text_box(&inner, Some(node), &text));
            }
        }
        self.fixup(&mut b);
        vec![b]
    }

    fn anon(&self, parent: &Rc<Style>, display: Display) -> LBox {
        let mut s = Style::inherit(parent);
        s.display = display;
        LBox::new(Rc::new(s), None, Kind::Block)
    }

    /// Normalise children so that layout sees well-formed block / inline / table structure.
    fn fixup(&self, b: &mut LBox) {
        if matches!(b.kind, Kind::Text(_) | Kind::Br | Kind::Replaced(_)) {
            return;
        }
        let disp = b.style.display;

        // Flex and grid containers: every child is an item; runs of text become anonymous items.
        if matches!(disp, Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid) && matches!(b.kind, Kind::Block) {
            let kids = std::mem::take(&mut b.children);
            let mut out: Vec<LBox> = Vec::new();
            let mut run: Vec<LBox> = Vec::new();
            let close = |run: &mut Vec<LBox>, out: &mut Vec<LBox>, me: &Builder, st: &Rc<Style>| {
                if run.iter().any(|c| !matches!(&c.kind, Kind::Text(t) if t.chars().all(|ch| ch.is_ascii_whitespace()))) {
                    let mut a = me.anon(st, Display::Block);
                    a.item = true;
                    a.children = std::mem::take(run);
                    out.push(a);
                } else {
                    run.clear();
                }
            };
            for mut c in kids {
                if matches!(c.kind, Kind::Text(_) | Kind::Br) {
                    run.push(c);
                    continue;
                }
                close(&mut run, &mut out, self, &b.style);
                if !c.style.is_abs() {
                    let d = c.style.display;
                    let blockified = match d {
                        Display::Inline | Display::InlineBlock => Display::Block,
                        Display::InlineTable => Display::Table,
                        Display::InlineFlex => Display::Flex,
                        Display::InlineGrid => Display::Grid,
                        other => other,
                    };
                    let lifted = c.style.z_index.is_some();
                    if b.style.old.on {
                        c.style = self.with_style(&c.style, |s| {
                            (s.flex_grow, s.flex_shrink, s.flex_basis) = (s.old.flex, s.old.flex, Size::Auto);
                            s.order = s.old.group;
                            (s.align_self, s.safety[2]) = (Align::Auto, 0);
                        });
                    }
                    if blockified != d || c.style.float != Float::None || lifted {
                        c.style = self.with_style(&c.style, |s| {
                            s.display = blockified;
                            s.float = Float::None;
                            s.lifted = lifted;
                        });
                    }
                    if matches!(c.kind, Kind::Inline) {
                        c.kind = Kind::Block;
                    }
                    c.item = true;
                }
                out.push(c);
            }
            close(&mut run, &mut out, self, &b.style);
            // They are painted in the order they are placed in, not only placed so (5.4).
            if out.iter().any(|c| c.style.order != 0 && !matches!(c.kind, Kind::Text(_))) {
                // One that is placed absolutely is no item, and keeps to the order of the document.
                out.sort_by_key(|c| if c.style.is_abs() { 0 } else { c.style.order });
            }
            b.children = out;
            return;
        }

        if matches!(disp, Display::Table | Display::InlineTable) {
            self.build_table(b);
            return;
        }
        if matches!(disp, Display::TableRow | Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup) {
            return; // handled by the enclosing table
        }

        // A child that reaches across all the columns parts what is before it from what is after:
        // each part flows through columns of its own, and the box itself has none.
        let spans = |c: &LBox| c.style.column_span && c.block_level() && !c.out_of_flow();
        if b.style.columns != (None, None) && matches!(b.kind, Kind::Block) && b.children.iter().any(spans) {
            let st = b.style.clone();
            let mut out: Vec<LBox> = Vec::new();
            let mut run: Vec<LBox> = Vec::new();
            let close = |run: &mut Vec<LBox>, out: &mut Vec<LBox>| {
                if run.iter().all(|c| matches!(&c.kind, Kind::Text(t) if t.trim().is_empty())) {
                    run.clear();
                    return;
                }
                let mut s = Style::inherit(&st);
                (s.display, s.columns, s.gap, s.column_rule) = (Display::Block, st.columns, st.gap, st.column_rule);
                let mut part = LBox::new(Rc::new(s), None, Kind::Block);
                part.children = std::mem::take(run);
                self.fixup(&mut part);
                out.push(part);
            };
            for c in std::mem::take(&mut b.children) {
                if spans(&c) {
                    close(&mut run, &mut out);
                    out.push(c);
                } else {
                    run.push(c);
                }
            }
            close(&mut run, &mut out);
            b.children = out;
            b.style = self.with_style(&st, |s| s.columns = (None, None));
        }

        // Table parts without a table get an anonymous one.
        if b.children.iter().any(|c| table_part(c.style.display) && !c.out_of_flow() && !matches!(c.kind, Kind::Text(_))) {
            let kids = std::mem::take(&mut b.children);
            let mut run: Vec<LBox> = Vec::new();
            let inline_parent = matches!(b.kind, Kind::Inline);
            let close = |run: &mut Vec<LBox>, out: &mut Vec<LBox>, me: &Builder, st: &Rc<Style>| {
                if !run.is_empty() {
                    let mut t = me.anon(st, if inline_parent { Display::InlineTable } else { Display::Table });
                    t.children = std::mem::take(run);
                    me.fixup(&mut t);
                    out.push(t);
                }
            };
            let mut out = Vec::new();
            for c in kids {
                let is_part = table_part(c.style.display) && !c.out_of_flow() && !matches!(c.kind, Kind::Text(_));
                let ws = matches!(&c.kind, Kind::Text(t) if t.trim().is_empty());
                if is_part || (ws && !run.is_empty()) {
                    run.push(c);
                } else {
                    close(&mut run, &mut out, self, &b.style);
                    out.push(c);
                }
            }
            close(&mut run, &mut out, self, &b.style);
            b.children = out;
        }

        let has_block = b.children.iter().any(|c| c.block_level() && !c.out_of_flow());
        if matches!(b.kind, Kind::Inline) {
            if has_block {
                // A block inside an inline: promote the inline to a block container.
                b.style = self.with_style(&b.style, |s| s.display = Display::Block);
                b.kind = Kind::Block;
            } else {
                return;
            }
        }
        if !has_block {
            return;
        }
        let kids = std::mem::take(&mut b.children);
        let mut run: Vec<LBox> = Vec::new();
        let mut out: Vec<LBox> = Vec::new();
        let close = |run: &mut Vec<LBox>, out: &mut Vec<LBox>, me: &Builder, st: &Rc<Style>| {
            if run.is_empty() {
                return;
            }
            let meaningful = run.iter().any(|c| !c.out_of_flow() && !matches!(&c.kind, Kind::Text(t) if t.chars().all(|ch| ch.is_ascii_whitespace())));
            if meaningful {
                let mut a = me.anon(st, Display::Block);
                a.children = std::mem::take(run);
                out.push(a);
            } else {
                out.extend(run.drain(..).filter(|c| c.out_of_flow()));
            }
        };
        for c in kids {
            if c.block_level() && !c.out_of_flow() {
                close(&mut run, &mut out, self, &b.style);
                out.push(c);
            } else {
                run.push(c);
            }
        }
        close(&mut run, &mut out, self, &b.style);
        b.children = out;
    }
}

/// The content-box size of every box that is a query container.
pub fn container_sizes(b: &LBox, out: &mut crate::map::HashMap<NodeId, (f32, f32)>) {
    if let Some(n) = b.node {
        if b.style.container_type != 0 && n != usize::MAX {
            out.entry(n).or_insert((b.w, b.h));
        }
    }
    for c in &b.children {
        container_sizes(c, out);
    }
    for l in &b.lines {
        for f in &l.frags {
            if let FragKind::Atomic(c) = &f.kind {
                container_sizes(c, out);
            }
        }
    }
}

/// Does the inside of this box depend on its height? True when it, or a box that takes its
/// height from it, is a flex or grid container or has a percentage height.
fn height_sensitive(b: &LBox) -> bool {
    if b.is_flex() || b.is_grid() || b.is_table() {
        return true;
    }
    let share = Size::is_share;
    b.children.iter().any(|c| match c.kind {
        Kind::Text(_) | Kind::Br => false,
        Kind::Inline => height_sensitive(c),
        Kind::Block if c.node.is_none() && height_sensitive(c) => true,
        _ => share(c.style.height) || share(c.style.min_height) || share(c.style.max_height),
    })
}

// ───────────────────────────── floats ─────────────────────────────

#[derive(Default)]
pub struct Floats {
    left: Vec<[f32; 4]>,
    right: Vec<[f32; 4]>,
    last_top: f32,
}

impl Floats {
    fn new() -> Floats {
        Floats { left: Vec::new(), right: Vec::new(), last_top: f32::MIN }
    }
    fn band(&self, y: f32, h: f32, x0: f32, x1: f32) -> (f32, f32) {
        let (mut l, mut r) = (x0, x1);
        let y1 = y + h.max(0.01);
        for f in &self.left {
            if f[3] > y && f[1] < y1 && f[2] > f[0] {
                l = l.max(f[2]);
            }
        }
        for f in &self.right {
            if f[3] > y && f[1] < y1 && f[2] > f[0] {
                r = r.min(f[0]);
            }
        }
        (l, r)
    }
    fn next_y(&self, y: f32) -> Option<f32> {
        self.left.iter().chain(&self.right).map(|f| f[3]).filter(|&b| b > y).min_by(|a, b| a.total_cmp(b))
    }
    fn clear_y(&self, c: Clear) -> f32 {
        let mut y = f32::MIN;
        if matches!(c, Clear::Left | Clear::Both) {
            for f in &self.left {
                y = y.max(f[3]);
            }
        }
        if matches!(c, Clear::Right | Clear::Both) {
            for f in &self.right {
                y = y.max(f[3]);
            }
        }
        y
    }
    fn bottom(&self) -> f32 {
        self.left.iter().chain(&self.right).map(|f| f[3]).fold(f32::MIN, f32::max)
    }
    fn any(&self) -> bool {
        !self.left.is_empty() || !self.right.is_empty()
    }
}

// ───────────────────────────── layout ─────────────────────────────

fn split(m: f32) -> (f32, f32) {
    if m >= 0.0 { (m, 0.0) } else { (0.0, m) }
}
fn merge(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    (a.0.max(b.0), a.1.min(b.1))
}
fn sum(m: (f32, f32)) -> f32 {
    m.0 + m.1
}

pub fn shift(b: &mut LBox, dx: f32, dy: f32) {
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    nudge(b, dx, dy);
    nudge_lines(b, dx, dy);
    for c in &mut b.children {
        shift(c, dx, dy);
    }
    for f in b.lines.iter_mut().flat_map(|l| &mut l.frags) {
        if let FragKind::Atomic(a) = &mut f.kind {
            shift(a, dx, dy);
        }
    }
}

/// Move a box itself, and nothing in it.
pub(crate) fn nudge(b: &mut LBox, dx: f32, dy: f32) {
    b.x += dx;
    b.y += dy;
    b.static_pos.0 += dx;
    b.static_pos.1 += dy;
    if let Some(m) = &mut b.matrix {
        **m = crate::effects::around(m, dx, dy);
    }
    if let Some(bl) = &mut b.baseline {
        *bl += dy;
    }
    if let Some(bl) = &mut b.last_baseline {
        *bl += dy;
    }
    for r in &mut b.rules {
        *r += dx;
    }
}

/// Move the lines of a box, but not the boxes in them.
pub(crate) fn nudge_lines(b: &mut LBox, dx: f32, dy: f32) {
    for l in &mut b.lines {
        l.y += dy;
        l.baseline += dy;
        for f in &mut l.frags {
            f.x += dx;
            f.y += dy;
        }
    }
}

pub(crate) type Rect = (f32, f32, f32, f32);

/// What of a box's content shows, if it cuts any off.
pub fn clip_box(b: &LBox) -> Option<Rect> {
    if !b.style.clips() || b.node == Some(usize::MAX) {
        return None;
    }
    let mut r = b.padding_box();
    let all = b.style.overflow == Overflow::Visible && b.style.holds;
    if b.style.overflow_x == Overflow::Visible && !all {
        (r.0, r.2) = (-1e6, 1e6);
    }
    if b.style.overflow_y == Overflow::Visible && !all {
        (r.1, r.3) = (-1e6, 1e8);
    }
    Some(r)
}

/// The layers in a box, those furthest down first, each with what the boxes between leave of it.
pub fn layers(b: &LBox) -> Vec<(&LBox, Option<Rect>)> {
    fn under<'b>(b: &'b LBox, cut: Option<Rect>, out: &mut Vec<(&'b LBox, Option<Rect>)>) {
        let atoms = b.lines.iter().flat_map(|l| &l.frags).filter_map(|f| if let FragKind::Atomic(a) = &f.kind { Some(&**a) } else { None });
        for c in b.children.iter().chain(atoms) {
            if c.style.layered() {
                // The boxes between are not what one placed absolutely is placed by, or they would be layers.
                out.push((c, cut.filter(|_| !c.style.is_abs())));
            } else if !c.style.veils() {
                let own = clip_box(c);
                under(c, cut.zip(own).map(|(a, b)| (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3))).or(cut).or(own), out);
            }
        }
    }
    let mut out = Vec::new();
    if b.style.veils() {
        return out;
    }
    under(b, None, &mut out);
    out.sort_by_key(|p| p.0.style.z_index.unwrap_or(0));
    out
}

/// Does a box cut off what sticks out of it of this one, which is a layer in it?
pub fn cuts(b: &LBox, layer: &LBox) -> bool {
    match layer.style.position {
        Position::Fixed => b.style.contains_fixed(),
        Position::Absolute => b.style.contains_abs(),
        _ => true,
    }
}

/// The columns a box flows its content through: how many, how wide each, and the gap between two.
fn columns(st: &Style, w: f32) -> Option<(usize, f32, f32)> {
    let (count, least) = st.columns;
    if count.is_none() && least.is_none() {
        return None;
    }
    let gap = match st.gap.1 {
        Size::Auto => st.font_size,
        g => g.or0(w),
    };
    let fit = least.map(|l| ((w + gap) / (l.max(1.0) + gap)).floor().max(1.0) as u32);
    let n = match (count, fit) {
        (Some(c), Some(f)) => c.min(f),
        (c, f) => c.or(f).unwrap_or(1),
    }
    .clamp(1, 1000) as usize;
    Some((n, ((w - gap * (n - 1) as f32) / n as f32).max(0.0), gap))
}

/// May a box be cut between two columns? Else it goes to one of them whole.
fn breakable(c: &LBox) -> bool {
    matches!(c.kind, Kind::Block)
        && !c.out_of_flow()
        && !c.is_table()
        && !c.is_flex()
        && !c.is_grid()
        && !c.bfc_root()
        && !matches!(c.style.breaks[0], Break::Avoid | Break::AvoidColumn)
        && c.matrix.is_none()
        && (c.lines.len() > 1 || c.children.iter().any(|k| !k.out_of_flow()))
}

/// What a box with columns holds, as the pieces that may each go to a column of their own: lines,
/// and boxes that are not to be cut. Each has its top, its bottom, and whether a column must start at it.
#[derive(Default)]
struct Pieces {
    out: Vec<(f32, f32, bool)>,
    /// The top edge of the boxes that the next piece is the first thing in: it goes where they go.
    lead: Option<f32>,
    forced: bool,
}

impl Pieces {
    fn push(&mut self, top: f32, bottom: f32) {
        let top = self.lead.take().map_or(top, |l| l.min(top));
        self.out.push((top, bottom, std::mem::take(&mut self.forced)));
    }

    fn of(&mut self, b: &LBox) {
        for l in &b.lines {
            self.push(l.y, l.y + l.h);
        }
        for c in &b.children {
            if c.out_of_flow() {
                continue;
            }
            let (top, bottom) = (c.y - c.p[0] - c.b[0], c.y + c.h + c.p[2] + c.b[2]);
            self.forced |= c.style.breaks[1] == Break::Column;
            let mark = self.out.len();
            if breakable(c) {
                self.lead = Some(self.lead.map_or(top, |l| l.min(top)));
                self.of(c);
            }
            if self.out.len() > mark {
                let last = self.out.last_mut().unwrap();
                last.1 = last.1.max(bottom);
            } else {
                self.push(top, bottom);
            }
            self.forced |= c.style.breaks[2] == Break::Column;
        }
    }
}

/// Where each column starts in content laid out as one long column, if none is to be taller than `tall`.
fn column_starts(pieces: &[(f32, f32, bool)], top: f32, tall: f32) -> Vec<f32> {
    let mut starts = vec![top];
    for (i, &(t, b, forced)) in pieces.iter().enumerate() {
        let from = *starts.last().unwrap();
        if i > 0 && t > from + 0.01 && (forced || b - from > tall + 0.01) {
            starts.push(t);
        }
    }
    starts
}

fn column_of(starts: &[f32], y: f32) -> usize {
    starts.partition_point(|s| *s <= y + 0.01).max(1) - 1
}

/// Move what is in a box, laid out as one long column, to the columns it falls in.
fn to_columns(b: &mut LBox, starts: &[f32], top: f32, step: f32) {
    let to = |y: f32| {
        let k = column_of(starts, y);
        (k as f32 * step, top - starts[k], starts.get(k + 1).copied())
    };
    for l in &mut b.lines {
        let (dx, dy, _) = to(l.y);
        l.y += dy;
        l.baseline += dy;
        for f in &mut l.frags {
            f.x += dx;
            f.y += dy;
            if let FragKind::Atomic(a) = &mut f.kind {
                shift(a, dx, dy);
            }
        }
    }
    for c in &mut b.children {
        if c.style.is_abs() {
            let (dx, dy, _) = to(c.static_pos.1);
            shift(c, dx, dy);
            continue;
        }
        let (dx, dy, end) = to(c.y - c.p[0] - c.b[0]);
        if c.out_of_flow() || !breakable(c) {
            shift(c, dx, dy);
            continue;
        }
        to_columns(c, starts, top, step);
        // The box itself stays with its top edge, and ends where that column does.
        if let Some(end) = end.filter(|e| c.y + c.h > *e) {
            c.h = (end - c.y).max(0.0);
        }
        c.x += dx;
        c.y += dy;
        c.static_pos.0 += dx;
        c.static_pos.1 += dy;
        if let Some(bl) = &mut c.baseline {
            *bl += dy;
        }
    }
}

/// Flow the content of a box, laid out as one long column `tall`, through its columns, as evenly
/// as it will go. Answers how tall the columns came out.
fn flow_columns(b: &mut LBox, (n, wide, gap): (usize, f32, f32), tall: f32, spec_h: Option<f32>) -> f32 {
    let mut pieces = Pieces::default();
    pieces.of(b);
    let pieces = pieces.out;
    if pieces.is_empty() {
        return tall;
    }
    let top = b.y;
    let count = |h: f32| column_starts(&pieces, top, h).len();
    // The least height at which no more columns are needed than there are.
    let (mut low, mut high) = (tall / n as f32, tall.max(1.0));
    if count(low) > n {
        for _ in 0..24 {
            let mid = (low + high) / 2.0;
            if count(mid) > n {
                low = mid;
            } else {
                high = mid;
            }
        }
        low = high;
    }
    // A box with a height of its own has columns no taller: what is left over goes on to its right.
    let starts = column_starts(&pieces, top, spec_h.map_or(low, |h| h.min(low)));
    let used = pieces.iter().map(|&(t, bottom, _)| bottom - starts[column_of(&starts, t)]).fold(0.0, f32::max);
    to_columns(b, &starts, top, wide + gap);
    b.rules = (1..starts.len()).map(|k| b.x + k as f32 * (wide + gap) - gap / 2.0).collect();
    used
}

/// Move what is in a form control down by half the room that its line leaves.
fn centre(b: &mut LBox, spare: f32) {
    // What does not fit into a button stays at its top.
    if spare == 0.0 || (spare < 0.0 && b.style.overflow != Overflow::Hidden) {
        return;
    }
    let (x, y, at) = (b.x, b.y, b.static_pos);
    shift(b, 0.0, (spare / 2.0).floor());
    (b.x, b.y, b.static_pos) = (x, y, at);
}

enum Item {
    Text(String, Rc<Style>, Option<NodeId>),
    Start(Rc<Style>, Option<NodeId>),
    End,
    Atomic(LBox),
    Float(LBox),
    Abs(LBox),
    /// With the node, where a caret can stand on the line that it ends.
    Br(Rc<Style>, Option<NodeId>),
}

fn flatten(children: Vec<LBox>, out: &mut Vec<Item>) {
    for c in children {
        match c.kind {
            Kind::Text(t) => out.push(Item::Text(t, c.style, c.node)),
            Kind::Br => out.push(Item::Br(c.style, c.node)),
            Kind::Inline if !c.out_of_flow() => {
                out.push(Item::Start(c.style, c.node));
                flatten(c.children, out);
                out.push(Item::End);
            }
            _ => {
                if c.style.is_abs() {
                    out.push(Item::Abs(c))
                } else if c.style.float != Float::None {
                    out.push(Item::Float(c))
                } else {
                    out.push(Item::Atomic(c))
                }
            }
        }
    }
}

struct Open {
    style: Rc<Style>,
    node: Option<NodeId>,
    start_x: f32,
    frag_idx: usize,
    left_edge: bool,
    shift: f32,
    inside: Option<Rc<Inside>>,
    metrics: (f32, f32, f32, f32), // asc, desc (with half-leading), font ascent, font descent
}

struct Ifc {
    frags: Vec<Frag>,
    x: f32,
    y: f32,
    left: f32,
    right: f32,
    has_content: bool,
    last_space: bool,
    trail_w: f32,
    open: Vec<Open>,
    lines: Vec<Line>,
    bx: f32,
    bw: f32,
    strut: (f32, f32),
    align: TextAlign,
    deferred: Vec<LBox>,
    oof: Vec<LBox>,
    /// Which of these are placed by the line under way, and how far along it.
    /// Whether there was something on it before them is told too.
    hang: Vec<(usize, f32, bool)>,
    rtl: bool,
    cb_h: Option<f32>,
    shift: f32,
    inside: Option<Rc<Inside>>,
    /// The last two characters on the line, if it may not end after them for another reason.
    last: Option<char>,
    older: Option<char>,
    /// How the last line is aligned, and one that ends where the text says; whether this is one, and
    /// whether there is no more text.
    align_last: TextAlign,
    ending: bool,
    done: bool,
}

impl Ifc {
    /// How far the line is moved by the alignment of its text.
    fn off(&self) -> f32 {
        let free = (self.right - self.left - self.x).max(0.0);
        match self.way() {
            TextAlign::Right => free,
            TextAlign::Center => free / 2.0,
            TextAlign::End if !self.rtl => free,
            TextAlign::Start | TextAlign::Justify if self.rtl => free,
            _ => 0.0,
        }
    }
    /// How the line that is being ended is aligned: one that the text does not run on from has a say of its own.
    fn way(&self) -> TextAlign {
        if self.ending { self.align_last } else { self.align }
    }
    /// May the line end before this character?
    fn ends_before(&self, c: char, wrap: bool, how: WordBreak) -> bool {
        wrap && self.last.is_none_or(|a| crate::breaks::between(self.older, a, c, how))
    }
    fn room(&self) -> f32 {
        self.right - self.left - self.x + 0.01
    }
}

enum Seg<'a> {
    Word(&'a str),
    Space,
    Pre(&'a str),
    Newline,
}

fn segments(text: &str, ws: WhiteSpace) -> Vec<Seg<'_>> {
    let collapse = ws.joins();
    let keep_nl = !matches!(ws, WhiteSpace::Normal | WhiteSpace::Nowrap);
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' && keep_nl {
            out.push(Seg::Newline);
            i += 1;
        } else if c == b'\r' && keep_nl {
            i += 1;
        } else if matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0C) {
            let s = i;
            while i < b.len() && matches!(b[i], b' ' | b'\t' | 0x0C) || (i < b.len() && !keep_nl && matches!(b[i], b'\n' | b'\r')) {
                i += 1;
            }
            if collapse {
                out.push(Seg::Space);
            } else {
                out.push(Seg::Pre(&text[s..i]));
            }
        } else {
            let s = i;
            while i < b.len() && !matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0C) {
                i += 1;
            }
            out.push(Seg::Word(&text[s..i]));
        }
    }
    out
}

/// The text as it is set: without the hyphens that might show, if none are to.
fn worded<'t>(text: &'t str, st: &Style) -> std::borrow::Cow<'t, str> {
    let text = transform(text, st.text_transform);
    if !st.rare_down.is_empty() && st.word(crate::css::Prop::Hyphens) == "none" && text.contains(SOFT) { text.replace(SOFT, "").into() } else { text }
}

pub(crate) fn transform(text: &str, t: TextTransform) -> std::borrow::Cow<'_, str> {
    match t {
        TextTransform::None => text.into(),
        TextTransform::Uppercase => text.to_uppercase().into(),
        TextTransform::Lowercase => text.to_lowercase().into(),
        TextTransform::Capitalize => {
            let mut out = String::with_capacity(text.len());
            let mut start = true;
            for c in text.chars() {
                if start && c.is_alphanumeric() {
                    // A word that begins with a digit has had its first letter: "2day" stays as it is.
                    out.extend(c.to_uppercase());
                    start = false;
                } else {
                    out.push(c);
                    if c.is_whitespace() {
                        start = true;
                    }
                }
            }
            out.into()
        }
    }
}

/// Is text at `x` more of the piece `f`, in the same style and from the same node?
///
/// Spaces that the letters of the font do not have the width of end a piece, as it is painted by those.
fn goes_on(f: &Frag, ff: usize, x: f32, st: &Rc<Style>, node: Option<NodeId>, font: usize) -> bool {
    let apart = |t: &str| t == "\t" || st.word_spacing != 0.0 && t.ends_with(' ');
    !matches!(&f.kind, FragKind::Text { text, .. } if apart(text)) && ff == font && Rc::ptr_eq(&f.style, st) && f.node == node && (f.x + f.w - x).abs() < 0.01
}

pub struct Lay<'a> {
    pub fonts: &'a mut Fonts,
    pub vw: f32,
    pub vh: f32,
    font_cache: HashMap<(usize, u16, bool, usize, bool, u32), usize>,
    warped: bool,
    /// What subgrids have from the grids they are in, by the number of their box.
    leases: HashMap<u32, Rc<grid::Lease>>,
    /// The bottom of the table around what is being positioned.
    table_area: Rect,
    /// The grid that absolutely positioned boxes are placed against just now, and its padding.
    held: Option<(Rc<grid::Held>, [f32; 4])>,
    /// What boxes placed in the window are placed against instead, in a box that holds even those.
    window: Option<(f32, f32, f32, f32)>,
    /// The container of the box about to be laid out runs right to left.
    rtl: bool,
    /// What copies of boxes were laid out to find out.
    measured: HashMap<flex::MeasureKey, flex::Measured>,
    /// What is being laid out is such a copy: only its height and its baselines matter.
    measuring: bool,
    /// The least and greatest widths of the content of boxes that have been asked.
    widths: HashMap<(u32, u32, u64), (f32, f32)>,
    /// While widths are asked for: the height of the box they are of, or of what it is in, if known.
    tall: Option<f32>,
}

impl<'a> Lay<'a> {
    pub fn new(fonts: &'a mut Fonts, vw: f32, vh: f32) -> Lay<'a> {
        Lay { fonts, vw, vh, font_cache: HashMap::default(), warped: false, leases: HashMap::default(), held: None, window: None, table_area: (0.0, 0.0, 0.0, 0.0), rtl: false, tall: None, measured: HashMap::default(), measuring: false, widths: HashMap::default() }
    }

    pub fn font_for(&mut self, st: &Style) -> usize {
        let key = (Rc::as_ptr(&st.font_family) as *const u8 as usize, st.font_weight, st.italic, Rc::as_ptr(&st.look) as usize, st.letter_spacing != 0.0, if self.fonts.sized { st.font_size.to_bits() } else { 0 });
        if let Some(&f) = self.font_cache.get(&key) {
            return f;
        }
        let f = self.fonts.resolve_as(&st.font_family, st.font_weight, st.italic, &st.look, st.letter_spacing != 0.0, st.font_size);
        self.font_cache.insert(key, f);
        f
    }

    fn text_width(&mut self, st: &Style, font: usize, text: &str) -> f32 {
        self.fonts.width(font, st.font_size, st.letter_spacing, text)
    }

    /// How far a tab goes from `at` on its line: to the next stop, if that is half a figure away or more
    /// (Text 3, 4.2).
    fn tab(&mut self, st: &Style, font: usize, at: f32) -> f32 {
        let stop = match st.said(crate::css::Prop::TabSize) {
            Some(crate::rare::R::Len(l)) => l.or0(0.0),
            _ => st.count(crate::css::Prop::TabSize) * (self.fonts.advance(font, st.font_size, ' ') + st.letter_spacing + st.word_spacing),
        };
        if stop <= 0.0 {
            return 0.0;
        }
        let to = (((at + 0.01) / stop).floor() + 1.0) * stop - at;
        // One that is too near to be seen is passed by.
        if to < self.fonts.advance(font, st.font_size, ' ') / 2.0 { to + stop } else { to }
    }

    /// How much closer text stands to the piece before it on the line, if it goes on from there.
    fn joint(&mut self, ifc: &Ifc, s: &str, st: &Rc<Style>, node: Option<NodeId>, font: usize) -> f32 {
        let (Some(f), Some(first)) = (ifc.frags.last(), s.chars().next()) else { return 0.0 };
        match &f.kind {
            FragKind::Text { text, font: ff } if goes_on(f, *ff, ifc.x, st, node, font) => match text.chars().next_back() {
                Some(last) => self.fonts.joint(font, st.font_size, last, first),
                None => 0.0,
            },
            _ => 0.0,
        }
    }

    /// (asc, desc) including half-leading, plus raw font ascent and descent.
    fn metrics(&mut self, st: &Style) -> (f32, f32, f32, f32) {
        let f = self.font_for(st);
        let face = self.fonts.face(f);
        // Whole-pixel font metrics, as the mainstream engines use, keep baselines on the pixel grid.
        let (a, d) = ((face.ascent * st.font_size).round(), (face.descent * st.font_size).round());
        let normal = a + d + (face.line_gap * st.font_size).round();
        let lh = st.line_height_px(normal);
        // Half-leading is floored above the text so baselines stay on whole pixels.
        let asc = a + ((lh - (a + d)) / 2.0).floor();
        (asc, lh - asc, a, d)
    }

    pub fn layout_root(&mut self, root: &mut LBox) {
        let mut fl = Floats::new();
        let (vw, vh) = (self.vw, self.vh);
        root.forced_h = Some(vh);
        self.layout_block(root, 0.0, vw, Some(vh), 0.0, &mut fl, None);
        self.warped = false;
        self.finalize(root, (0.0, 0.0, vw, vh), Some(vh));
        root.warped = self.warped;
    }

    fn replaced_size(&self, b: &LBox) -> (f32, f32) {
        match &b.kind {
            Kind::Replaced(Replaced::Image(Some(i))) => i.natural(),
            Kind::Replaced(Replaced::Canvas(_, w, h)) => (*w, *h),
            Kind::Replaced(Replaced::Image(None)) => (0.0, 0.0),
            Kind::Replaced(Replaced::Checkbox(_)) | Kind::Replaced(Replaced::Radio(_)) => (13.0, 13.0),
            Kind::Replaced(Replaced::Range(..)) => (129.0, 16.0),
            Kind::Replaced(Replaced::Color(_)) => (44.0, 23.0),
            Kind::Replaced(Replaced::Empty) => (300.0, 150.0),
            _ => (0.0, 0.0),
        }
    }

    fn spec_width(&self, b: &LBox, cb_w: f32) -> Option<f32> {
        let st = &b.style;
        st.width.resolve(cb_w).map(|w| if st.border_box { (w - self.px_hextra(st, cb_w)).max(0.0) } else { w })
    }
    fn px_hextra(&self, st: &Style, cb_w: f32) -> f32 {
        st.padding[1].or0(cb_w) + st.padding[3].or0(cb_w) + st.bw(1) + st.bw(3)
    }
    fn px_vextra(&self, st: &Style, cb_w: f32) -> f32 {
        st.padding[0].or0(cb_w) + st.padding[2].or0(cb_w) + st.bw(0) + st.bw(2)
    }
    fn clamp_w(&self, st: &Style, w: f32, cb_w: f32) -> f32 {
        let adj = if st.border_box { self.px_hextra(st, cb_w) } else { 0.0 };
        let mut w = w;
        if let Some(mx) = st.max_width.resolve(cb_w) {
            w = w.min((mx - adj).max(0.0));
        }
        if let Some(mn) = st.min_width.resolve(cb_w) {
            w = w.max(mn - adj);
        }
        w.max(0.0)
    }

    // ── intrinsic widths ──

    /// Min/max content widths of the box's margin box.
    fn intrinsic_outer(&mut self, b: &LBox) -> (f32, f32) {
        let tall = self.known_height(b, 0.0, self.tall);
        self.outer_widths(b, tall)
    }

    /// The same for a box whose content is `tall`, if that is known.
    fn outer_widths(&mut self, b: &LBox, tall: Option<f32>) -> (f32, f32) {
        let st = b.style.clone();
        let extra = self.px_hextra(&st, 0.0) + st.margin[1].or0(0.0) + st.margin[3].or0(0.0);
        let (mut mn, mut mx) = match st.width {
            Size::Px(w) if !b.is_table() => {
                let w = if st.border_box { (w - self.px_hextra(&st, 0.0)).max(0.0) } else { w };
                (w, w)
            }
            _ if b.is_replaced() && st.width.is_auto() => {
                let w = self.natural_size(b, tall, 0.0, self.tall).0;
                (w, w)
            }
            _ => match self.ratio(b).zip(tall).map(|(r, h)| self.across(b, r, h, 0.0)) {
                Some(w) if st.width.is_auto() => (w, w),
                _ => {
                    let (mut mn, mut mx) = self.widths_at(b, tall);
                    // Sizing 4, 5.1.1: limits of the height are limits of the width too, for a box that keeps its shape.
                    if let (Some(r), true) = (self.ratio(b), st.width.is_auto()) {
                        let (lo, hi) = self.limits_h(&st, 0.0, self.tall);
                        let lo = if lo > 0.0 { self.across(b, r, lo, 0.0) } else { 0.0 };
                        let hi = if hi.is_finite() { self.across(b, r, hi, 0.0).max(lo) } else { f32::INFINITY };
                        (mn, mx) = (mn.max(lo).min(hi), mx.max(lo).min(hi));
                    }
                    match st.width {
                        Size::Min => (mn, mn),
                        Size::Max => (mx, mx),
                        _ => (mn, mx),
                    }
                }
            },
        };
        let adj = if st.border_box { self.px_hextra(&st, 0.0) } else { 0.0 };
        let limit = |me: &mut Self, s: Size| match s {
            Size::Px(m) => Some((m - adj).max(0.0)),
            Size::Min => Some(me.widths_at(b, tall).0),
            Size::Max => Some(me.widths_at(b, tall).1),
            _ => None,
        };
        // Sizing 3, 5.2.2: a picture that is to be no wider than what it is in does not hold that apart.
        let shares = Size::is_share;
        if (b.is_replaced() || b.own_size.0) && (shares(st.width) || shares(st.max_width)) {
            mn = 0.0;
        }
        if let Some(m) = limit(self, st.max_width) {
            mn = mn.min(m);
            mx = mx.min(m);
        }
        if let Some(m) = limit(self, st.min_width) {
            mn = mn.max(m);
            mx = mx.max(m);
        }
        (mn + extra, mx + extra)
    }

    /// The width of a box that keeps its shape and says how tall it is.
    fn shaped_width(&mut self, b: &LBox, cb_w: f32, cb_h: Option<f32>) -> Option<f32> {
        if b.is_replaced() || b.style.aspect_ratio == 0.0 || !b.style.width.is_auto() {
            return None;
        }
        let h = b.style.height.known(cb_h)?;
        let h = if b.style.border_box { (h - self.px_vextra(&b.style, cb_w)).max(0.0) } else { h };
        let (lo, hi) = self.limits_h(&b.style, cb_w, cb_h);
        Some(self.across(b, self.ratio(b)?, h.clamp(lo, hi), cb_w))
    }

    /// The height of a box's content, if it is known before anything is laid out.
    fn known_height(&self, b: &LBox, cb_w: f32, cb_h: Option<f32>) -> Option<f32> {
        if b.own_size.1 {
            return None;
        }
        if b.node.is_none() && !b.item && b.style.height.is_auto() {
            return cb_h;
        }
        let h = b.style.height.known(cb_h)?;
        let h = if b.style.border_box { (h - self.px_vextra(&b.style, cb_w)).max(0.0) } else { h };
        let (lo, hi) = self.limits_h(&b.style, cb_w, cb_h);
        Some(h.clamp(lo, hi))
    }

    /// The least and the greatest width of the content of a box whose content is `tall`, if that is known.
    fn widths_at(&mut self, b: &LBox, tall: Option<f32>) -> (f32, f32) {
        let was = std::mem::replace(&mut self.tall, tall);
        let w = self.intrinsic_content(b);
        self.tall = was;
        w
    }

    /// The least and the greatest width of a box's content.
    fn intrinsic_content(&mut self, b: &LBox) -> (f32, f32) {
        let key = (b.id, self.tall.map_or(u32::MAX, f32::to_bits), self.lease_mark(b, false));
        if let Some(w) = self.widths.get(&key) {
            return *w;
        }
        let w = self.find_widths(b);
        self.widths.insert(key, w);
        w
    }

    fn find_widths(&mut self, b: &LBox) -> (f32, f32) {
        if let (true, Size::Px(w)) = (b.own_size.0, b.style.width) {
            return (w, w);
        }
        if b.is_replaced() {
            let w = match b.style.width {
                Size::Px(w) => w,
                _ => self.natural_size(b, self.tall, 0.0, None).0,
            };
            return (w, w);
        }
        // Contain 2, 3.1: it is as wide as if nothing were in it, or as it says it is then.
        if b.style.contains("size") || b.style.contains("inline-size") {
            let w = b.style.instead(0).unwrap_or(0.0);
            return (w, w);
        }
        if b.is_table() {
            return self.table_intrinsic(b);
        }
        if b.is_flex() && matches!(b.style.flex_direction, FlexDir::Row | FlexDir::RowReverse) {
            return self.row_widths(b);
        }
        let most = if b.is_flex() && b.style.flex_wrap { Some(self.limits_h(&b.style, 0.0, None).1).filter(|h| h.is_finite()) } else { None };
        if let (true, true, Some(h)) = (b.is_flex(), b.style.flex_wrap, self.tall.or(most)) {
            return self.columns_width(b, h);
        }
        if b.is_grid() {
            return self.grid_intrinsic(b);
        }
        if b.inline_content() {
            let indent = b.style.text_indent.or0(0.0);
            let mut s = Intr { line: indent, word: indent, ..Intr::default() };
            self.inline_intrinsic(&b.children, &mut s, wraps(b.style.white_space));
            s.end_line();
            return (s.min, s.max);
        }
        let (mut mn, mut mx) = (0.0f32, 0.0f32);
        let mut float_run = 0.0f32;
        for c in &b.children {
            if c.style.is_abs() {
                continue;
            }
            let (a, z) = self.intrinsic_outer(c);
            mn = mn.max(a);
            if c.style.float != Float::None {
                if c.style.clear != Clear::None {
                    float_run = 0.0;
                }
                float_run += z;
                mx = mx.max(float_run);
            } else {
                float_run = 0.0;
                mx = mx.max(z);
            }
        }
        (mn, mx)
    }

    /// `within`: may the lines of what these are in be broken?
    fn inline_intrinsic(&mut self, children: &[LBox], s: &mut Intr, within: bool) {
        for c in children {
            match &c.kind {
                Kind::Text(t) => {
                    let st = c.style.clone();
                    let font = self.font_for(&st);
                    let wrap = wraps(st.white_space);
                    let (how, _) = splitting(&st);
                    let least = st.overflow_wrap == OverflowWrap::Anywhere || st.word_break == WordBreak::BreakWord;
                    let mut first = true;
                    let text = worded(t, &st);
                    let sw = self.fonts.advance(font, st.font_size, ' ') + st.word_spacing + st.letter_spacing;
                    // What was written last: letters stand closer to some than to others.
                    let mut before = None;
                    let mut joint = |me: &mut Self, s: &str| {
                        let k = before.zip(s.chars().next()).map_or(0.0, |(a, b)| me.fonts.joint(font, st.font_size, a, b));
                        before = s.chars().next_back();
                        k
                    };
                    for seg in segments(&text, st.white_space) {
                        match seg {
                            Seg::Word(mut w) => {
                                while !w.is_empty() {
                                    let (p, rest) = w.split_at(if wrap { crate::breaks::first(w, how) } else { w.len() });
                                    w = rest;
                                    if p == "\u{200B}" && wrap {
                                        s.break_op();
                                        (s.last, s.older, first) = (None, None, false);
                                        continue;
                                    }
                                    s.meet(p.chars().next().unwrap_or(GLUE), if first { within } else { wrap }, how);
                                    first = false;
                                    let near = joint(self, p);
                                    if wrap && least {
                                        let each = self.fonts.widths(font, st.font_size, st.letter_spacing, p);
                                        s.add_loose(each.iter().sum(), near, each.iter().fold(0.0, |a: f32, &b| a.max(b)));
                                    } else {
                                        let ww = self.text_width(&st, font, p);
                                        s.add_near(ww, near);
                                    }
                                    (s.last, s.older) = crate::breaks::ending(p);
                                }
                            }
                            Seg::Space => {
                                s.space(sw + joint(self, " "), wrap);
                                (s.last, s.older) = (if wrap { None } else { s.last.map(|_| GLUE) }, None);
                                first = false;
                            }
                            Seg::Pre(p) => {
                                for run in p.split_inclusive('\t') {
                                    let spaces = run.trim_end_matches('\t');
                                    if st.white_space == WhiteSpace::BreakSpaces {
                                        for _ in spaces.chars() {
                                            s.add(sw);
                                            s.break_op();
                                        }
                                    } else {
                                        let ww = self.text_width(&st, font, spaces) + st.word_spacing * spaces.len() as f32 + joint(self, spaces);
                                        s.add(ww);
                                    }
                                    if run.len() > spaces.len() {
                                        let to = self.tab(&st, font, s.line + s.pending_space);
                                        s.add(to);
                                    }
                                }
                                if wrap {
                                    s.break_op();
                                }
                                (s.last, s.older) = (if wrap { None } else { Some(GLUE) }, None);
                            }
                            Seg::Newline => s.end_line(),
                        }
                    }
                }
                Kind::Br => s.end_line(),
                Kind::Inline if !c.out_of_flow() => {
                    let st = &c.style;
                    s.edge(st.margin[3].or0(0.0) + st.bw(3) + st.padding[3].or0(0.0));
                    self.inline_intrinsic(&c.children, s, wraps(st.white_space));
                    s.edge(st.margin[1].or0(0.0) + st.bw(1) + st.padding[1].or0(0.0));
                }
                _ => {
                    if c.style.is_abs() {
                        continue;
                    }
                    let (a, z) = self.intrinsic_outer(c);
                    if c.style.float != Float::None {
                        // It stands beside the line: spaces around it are where they would be without it.
                        s.min = s.min.max(a);
                        if c.style.clear != Clear::None {
                            s.max = s.max.max(s.line);
                            s.line -= std::mem::take(&mut s.floats);
                        }
                        s.line += z;
                        s.floats += z;
                        continue;
                    }
                    s.meet(THING, within, WordBreak::Normal);
                    s.line += s.pending_space + z;
                    s.pending_space = 0.0;
                    s.word += a;
                    s.min = s.min.max(s.word);
                    s.started = true;
                    (s.last, s.older) = (Some(THING), None);
                }
            }
        }
    }

    // ── block layout ──

    fn top_margin(&mut self, c: &LBox, cw: f32) -> (f32, f32) {
        let own = split(c.style.margin[0].or0(cw));
        if c.bfc_root() || c.is_replaced() || c.is_table() || c.p[0] != 0.0 {
            return own;
        }
        let st = &c.style;
        if st.padding[0].or0(cw) != 0.0 || st.bw(0) != 0.0 || c.inline_content() {
            return own;
        }
        match c.children.iter().find(|k| !k.out_of_flow()) {
            Some(k) if k.style.clear == Clear::None => merge(own, self.top_margin(k, cw)),
            _ => own,
        }
    }

    /// Lay out a block-level box whose border-box top edge is at `y`.
    #[allow(clippy::too_many_arguments)]
    fn layout_block(&mut self, b: &mut LBox, cb_x: f32, cb_w: f32, cb_h: Option<f32>, y: f32, fl: &mut Floats, forced_w: Option<f32>) {
        let st = b.style.clone();
        for i in 0..4 {
            b.p[i] = st.padding[i].or0(cb_w);
            b.b[i] = st.bw(i);
        }
        let extras = b.hextra();
        let mut ml = st.margin[3].or0(cb_w);
        let mut mr = st.margin[1].or0(cb_w);
        let from_right = std::mem::take(&mut self.rtl);
        let in_flow_block = forced_w.is_none() && !b.out_of_flow() && b.block_level();
        let replaced = b.is_replaced();
        let is_table = b.is_table();

        let (mut least_h, mut most_h) = if b.forced_h.is_some() || b.natural { (0.0, f32::INFINITY) } else { self.limits_h(&st, cb_w, cb_h) };
        let mut spec_h = b.forced_h.or_else(|| {
            let h = st.height.known(cb_h).filter(|_| !b.natural)?;
            let h = if st.border_box { (h - self.px_vextra(&st, cb_w)).max(0.0) } else { h };
            Some(if replaced || is_table { h } else { h.clamp(least_h, most_h) })
        });
        b.auto_h = spec_h.is_none();
        let mut tall = 0.0;
        let mut definite = true;
        let mut w = if replaced && forced_w.is_none() {
            match self.spec_width(b, cb_w) {
                Some(w) => w,
                None => self.natural_size(b, spec_h, cb_w, cb_h).0,
            }
        } else if let Some(w) = forced_w {
            w
        } else if is_table {
            let (mn, mx) = self.intrinsic_content(b);
            let avail = (cb_w - extras - ml - mr).max(0.0);
            match self.spec_width(b, cb_w) {
                Some(w) => w.max(mn),
                None => mx.min(avail).max(mn),
            }
        } else {
            self.tall = spec_h.filter(|_| !b.loose);
            match self.spec_width(b, cb_w) {
                Some(w) => w,
                None => match self.by_content(b, st.width, cb_w).or_else(|| self.shaped_width(b, cb_w, cb_h)) {
                    Some(w) => w,
                    // HTML, 15.5.1: a button is as wide as what is in it, whatever its `display`.
                    None if b.middle => self.by_content(b, Size::Fit, cb_w).unwrap_or(0.0),
                    None => {
                        definite = false;
                        cb_w - extras - ml - mr
                    }
                },
            }
        };
        if forced_w.is_none() || replaced {
            w = self.limit_w(b, w, cb_w);
        }
        self.tall = None;
        if in_flow_block && (definite || w + extras + ml + mr != cb_w) {
            let rem = cb_w - w - extras;
            let (la, ra) = (st.margin[3].is_auto(), st.margin[1].is_auto());
            if la && ra {
                ml = (rem / 2.0).max(0.0);
                mr = rem - ml;
            } else if la || (from_right && !ra) {
                ml = rem - mr;
            } else {
                mr = rem - ml;
            }
        }
        b.m = [st.margin[0].or0(cb_w), mr, st.margin[2].or0(cb_w), ml];
        b.mb = split(b.m[2]);
        b.w = w;
        b.x = cb_x + ml + b.b[3] + b.p[3];
        b.y = y + b.b[0] + b.p[0];

        // `min-height: min-content` and the like: as tall as it would be by itself.
        if (st.min_height.by_content() || st.max_height.by_content()) && b.forced_h.is_none() && !b.natural && !replaced && !is_table {
            let own = self.measure(b, cb_w, cb_h, w, true).h;
            if st.max_height.by_content() {
                most_h = own.max(least_h);
            }
            if st.min_height.by_content() {
                least_h = own;
                most_h = most_h.max(own);
            }
            spec_h = spec_h.map(|h| h.clamp(least_h, most_h));
        }

        if replaced {
            b.h = spec_h.unwrap_or_else(|| self.replaced_height(b, w, cb_w));
        } else if is_table {
            let least = match st.min_height {
                Size::Px(m) if !b.natural => Some(if st.border_box { (m - self.px_vextra(&st, cb_w)).max(0.0) } else { m }),
                _ => None,
            };
            b.h = self.layout_table(b, spec_h.map_or(least, |s| Some(s.max(least.unwrap_or(0.0)))));
        } else {
            let root = b.bfc_root();
            let mut own = Floats::new();
            let flr: &mut Floats = if root { &mut own } else { fl };
            // A box with an aspect ratio and no height of its own takes its height from its width.
            let mut shaped = false;
            let spec_h = match spec_h {
                None if st.aspect_ratio != 0.0 && !b.natural => {
                    b.auto_h = false;
                    shaped = true;
                    let ratio = (st.aspect_ratio.abs(), st.border_box);
                    let tall = self.down(b, ratio, w, cb_w).clamp(least_h, most_h);
                    // Sizing 4, 5.1.2, below: the rows of a grid have to know that height.
                    if b.is_grid() && st.min_height.is_auto() && st.overflow == Overflow::Visible {
                        Some(tall.max(self.measure(b, cb_w, cb_h, w, true).h.min(most_h)))
                    } else {
                        Some(tall)
                    }
                }
                other => other,
            };
            // What is inside may take shares of a height only if it is known.
            let known_h = spec_h.filter(|_| !b.loose);
            // An anonymous box passes on the height of what it is in (CSS 2, 9.2.1.1).
            let known_h = if b.node.is_none() && !b.item { known_h.or(cb_h) } else { known_h };
            // Content in columns is laid out as one column first, as wide as each will be.
            let cols = if b.is_flex() || b.is_grid() { None } else { columns(&st, w) };
            if let Some((_, wide, _)) = cols {
                b.w = wide;
            }
            b.follows = known_h.is_none();
            let content_h = if b.is_flex() {
                self.layout_flex(b, spec_h, cb_h)
            } else if b.is_grid() {
                self.layout_grid(b, spec_h, cb_h)
            } else if b.inline_content() {
                self.layout_inline(b, known_h, flr)
            } else {
                self.layout_block_children(b, known_h, flr)
            };
            let mut h = content_h;
            if root && own.any() {
                h = h.max(own.bottom() - b.y);
            }
            if let Some(cols) = cols {
                b.w = w;
                h = flow_columns(b, cols, h, spec_h);
            }
            if st.contains("size") {
                h = st.instead(1).unwrap_or(0.0);
            }
            b.h = match spec_h {
                // Sizing 4, 5.1.2: a box is not made to keep its shape at the cost of its content.
                Some(s) if shaped && st.min_height.is_auto() && st.overflow == Overflow::Visible => s.max(h.min(most_h)),
                Some(s) => s,
                None => h.max(0.0),
            };
            tall = h;
        }
        // min/max height
        let natural = if b.middle && !b.is_flex() && !b.is_grid() { Some(tall) } else { None };
        b.h = b.h.clamp(least_h, most_h);
        if replaced {
            b.baseline = None;
        }
        if let Some(tall) = natural {
            centre(b, b.h - tall);
        }
    }

    fn layout_block_children(&mut self, b: &mut LBox, spec_h: Option<f32>, fl: &mut Floats) -> f32 {
        let st = b.style.clone();
        let root = b.bfc_root();
        let top_through = !root && b.p[0] == 0.0 && b.b[0] == 0.0;
        let (cx, cw) = (b.x, b.w);
        let mut y = b.y;
        let mut pending = (0.0f32, 0.0f32);
        let mut first = true;
        let mut children = std::mem::take(&mut b.children);
        for c in &mut children {
            if c.style.is_abs() {
                // It starts at the right where the text does.
                let along = if c.style.in_line {
                    let indent = st.text_indent.or0(cw);
                    match st.text_align {
                        TextAlign::Right => (cw - indent).max(0.0) + indent,
                        TextAlign::End if !st.rtl => (cw - indent).max(0.0) + indent,
                        TextAlign::Center => (cw - indent).max(0.0) / 2.0 + indent,
                        _ if st.rtl => cw - indent,
                        _ => indent,
                    }
                } else if st.rtl {
                    cw
                } else {
                    0.0
                };
                c.static_pos = (cx + along, y + sum(pending));
                c.anchor.part[0] = if st.rtl { 1.0 } else { 0.0 };
                continue;
            }
            if c.style.float != Float::None {
                let fy = if first && top_through { y } else { y + sum(pending) };
                self.layout_float(c, cx, cw, spec_h, fy, fl);
                continue;
            }
            let cmt = self.top_margin(c, cw);
            self.rtl = st.rtl;
            let m = merge(pending, cmt);
            let mut top = if first && top_through { y } else { y + sum(m) };
            let mut cleared = false;
            if c.style.clear != Clear::None {
                let cy = fl.clear_y(c.style.clear);
                if cy > top {
                    (top, cleared) = (cy, true);
                }
            }
            // Blocks that establish a formatting context must not overlap floats.
            if (c.bfc_root() || c.is_replaced()) && fl.any() {
                let need = self.spec_width(c, cw).map_or(0.0, |w| w + self.px_hextra(&c.style, cw));
                loop {
                    let (l, r) = fl.band(top, 1.0, cx, cx + cw);
                    if (l == cx && r == cx + cw) || r - l >= need.max(1.0) {
                        if l > cx || r < cx + cw {
                            // Lay out in the narrowed band.
                            self.layout_block(c, l, r - l, spec_h, top, fl, None);
                        } else {
                            self.layout_block(c, cx, cw, spec_h, top, fl, None);
                        }
                        break;
                    }
                    match fl.next_y(top) {
                        Some(ny) => top = ny,
                        None => {
                            self.layout_block(c, cx, cw, spec_h, top, fl, None);
                            break;
                        }
                    }
                }
            } else {
                self.layout_block(c, cx, cw, spec_h, top, fl, None);
            }
            let bottom = c.y + c.h + c.p[2] + c.b[2];
            let border_top = c.y - c.p[0] - c.b[0];
            // An empty box that was moved below floats takes what it is in along with it.
            let collapsing = !cleared && bottom == border_top && c.lines.is_empty() && !c.bfc_root() && c.auto_h && !c.is_replaced();
            if collapsing {
                pending = merge(m, c.mb);
            } else {
                y = bottom;
                pending = c.mb;
                first = false;
            }
            if b.baseline.is_none() || c.baseline.is_some() {
                b.baseline = c.baseline.or(b.baseline);
            }
        }
        b.children = children;
        let bottom_through = !root && b.auto_h && b.p[2] == 0.0 && b.b[2] == 0.0 && matches!(st.min_height, Size::Auto | Size::Px(0.0));
        if bottom_through {
            b.mb = merge(pending, split(b.m[2]));
            y - b.y
        } else {
            y + sum(pending) - b.y
        }
    }

    // ── flex and grid items ──

    /// Give an item that has been laid out a new height. Inline layout uses its boxes up, so a
    /// box whose insides depend on its height is laid out again from the copy made beforehand.
    /// If `loose`, shares of the height are not to be taken.
    #[allow(clippy::too_many_arguments)]
    fn set_height(&mut self, c: &mut LBox, fresh: Option<LBox>, h: f32, loose: bool, cw: f32, cb_h: Option<f32>, fw: Option<f32>) {
        match fresh {
            Some(mut fresh) => {
                (fresh.forced_h, fresh.loose) = (Some(h), loose);
                self.layout_block(&mut fresh, 0.0, cw, cb_h, 0.0, &mut Floats::new(), fw);
                (fresh.forced_h, fresh.loose) = (None, false);
                *c = fresh;
            }
            None => {
                if c.middle && !c.is_flex() && !c.is_grid() {
                    centre(c, h - c.h);
                }
                c.h = h;
                (c.auto_h, c.follows) = (false, loose);
            }
        }
    }

    fn shrink_width(&mut self, c: &LBox, cw: f32) -> Option<f32> {
        if c.is_replaced() || c.is_table() {
            return None;
        }
        let w = match self.spec_width(c, cw).or_else(|| self.by_content(c, c.style.width, cw)).or_else(|| self.shaped_width(c, cw, None)) {
            Some(w) => w,
            None => {
                let tall = self.known_height(c, cw, None);
                let (mn, mx) = self.widths_at(c, tall);
                let st = &c.style;
                let avail = cw - self.px_hextra(st, cw) - st.margin[1].or0(cw) - st.margin[3].or0(cw);
                mx.min(avail.max(mn))
            }
        };
        Some(self.limit_w(c, w, cw))
    }

    fn layout_float(&mut self, c: &mut LBox, cx: f32, cw: f32, cb_h: Option<f32>, y_min: f32, fl: &mut Floats) {
        let fw = self.shrink_width(c, cw);
        let mut inner = Floats::new();
        self.layout_block(c, 0.0, cw, cb_h, 0.0, &mut inner, fw);
        let mw = c.w + c.hextra() + c.m[1] + c.m[3];
        let mh = c.h + c.p[0] + c.p[2] + c.b[0] + c.b[2] + c.m[0] + c.m[2];
        let mut y = y_min.max(fl.last_top);
        if c.style.clear != Clear::None {
            y = y.max(fl.clear_y(c.style.clear));
        }
        let (l, r) = loop {
            let (l, r) = fl.band(y, mh, cx, cx + cw);
            if r - l >= mw - 0.01 || (l <= cx && r >= cx + cw) {
                break (l, r);
            }
            match fl.next_y(y) {
                Some(ny) => y = ny,
                None => break (l, r),
            }
        };
        let x = if c.style.float == Float::Left { l } else { r - mw };
        shift(c, x, y + c.m[0]);
        let rect = [x, y, x + mw, y + mh];
        if c.style.float == Float::Left { fl.left.push(rect) } else { fl.right.push(rect) }
        fl.last_top = y;
    }

    // ── inline layout ──

    fn new_band(&self, ifc: &mut Ifc, fl: &Floats) {
        let (l, r) = fl.band(ifc.y, ifc.strut.0 + ifc.strut.1, ifc.bx, ifc.bx + ifc.bw);
        ifc.left = l;
        ifc.right = r;
    }

    /// Share out the room left on a line among the spaces in it, each word becoming a piece of its own.
    fn justify(&mut self, ifc: &mut Ifc) {
        let free = ifc.right - ifc.left - ifc.x;
        if free <= 0.0 || ifc.frags.iter().all(|f| !matches!(&f.kind, FragKind::Text { text, .. } if text.contains(' '))) {
            return;
        }
        // Where the spaces end, by where things stand now.
        let mut stops = Vec::new();
        let mut words = Vec::with_capacity(ifc.frags.len() * 4);
        for f in std::mem::take(&mut ifc.frags) {
            let FragKind::Text { text, font } = &f.kind else {
                words.push(f);
                continue;
            };
            let wide = if text.contains(' ') { self.fonts.widths(*font, f.style.font_size, f.style.letter_spacing, text) } else { Vec::new() };
            let (mut x, mut at, mut left) = (f.x, 0, text.len());
            for word in text.split_inclusive(' ') {
                left -= word.len();
                let n = word.chars().count();
                let w = if left == 0 { f.x + f.w - x } else { wide[at..at + n].iter().sum() };
                words.push(Frag { x, w, kind: FragKind::Text { text: word.to_string(), font: *font }, ..f.clone() });
                (x, at) = (x + w, at + n);
                if word.ends_with(' ') {
                    stops.push(x);
                }
            }
        }
        let each = free / stops.len() as f32;
        let by = |x: f32| stops.partition_point(|s| *s <= x + 0.01) as f32 * each;
        for f in &mut words {
            let (a, z) = (by(f.x), by(f.x + f.w));
            f.x += a;
            if !matches!(f.kind, FragKind::Atomic(_)) {
                f.w += z - a;
            }
        }
        ifc.frags = words;
        ifc.x = ifc.right - ifc.left;
    }

    fn finish_line(&mut self, ifc: &mut Ifc, fl: &mut Floats, forced: bool) {
        ifc.ending = forced || ifc.done;
        let cut = !forced && !ifc.last_space;
        if let Some(Frag { kind: FragKind::Text { text, font }, w, style, .. }) = ifc.frags.last_mut().filter(|_| cut) {
            if text.ends_with(SOFT) {
                let more = self.fonts.measure(*font, style.font_size, &style.hyphen());
                *w += more;
                ifc.x += more;
            }
        }
        (ifc.last, ifc.older) = (None, None);
        // Drop a collapsible trailing space.
        if ifc.last_space && ifc.trail_w > 0.0 {
            if let Some(f) = ifc.frags.last_mut() {
                if let FragKind::Text { text, .. } = &mut f.kind {
                    if text.ends_with(' ') {
                        text.pop();
                        f.w -= ifc.trail_w;
                        ifc.x -= ifc.trail_w;
                        if text.is_empty() {
                            ifc.frags.pop();
                        }
                    }
                }
            }
        }
        ifc.trail_w = 0.0;
        ifc.last_space = true;
        if !ifc.has_content && !forced {
            self.hang(ifc, 0.0);
            return;
        }
        // Emit pieces for inline boxes still open at the end of this line.
        for i in (0..ifc.open.len()).rev() {
            let o = &mut ifc.open[i];
            let st = o.style.clone();
            let w = ifc.x - o.start_x;
            let frag = Frag {
                x: o.start_x,
                y: 0.0,
                w,
                h: o.metrics.2 + o.metrics.3,
                style: st,
                node: o.node,
                kind: FragKind::Box { left: o.left_edge, right: false },
                asc: o.metrics.0,
                desc: o.metrics.1,
                shift: o.shift,
                font_asc: o.metrics.2,
                valign: VAlignC::Baseline,
                inside: o.inside.clone(),
            };
            let idx = o.frag_idx.min(ifc.frags.len());
            o.start_x = 0.0;
            o.frag_idx = 0;
            o.left_edge = false;
            ifc.frags.insert(idx, frag);
        }
        if ifc.way() == TextAlign::Justify {
            self.justify(ifc);
        }
        let mut frags = std::mem::take(&mut ifc.frags);
        let (mut asc, mut desc) = ifc.strut;
        for f in &frags {
            if matches!(f.valign, VAlignC::Top | VAlignC::Bottom) {
                continue;
            }
            asc = asc.max(f.asc - f.shift);
            desc = desc.max(f.desc + f.shift);
        }
        let mut h = asc + desc;
        // What stands at the top makes room below the baseline, and the other way about.
        for f in &frags {
            if matches!(f.valign, VAlignC::Top | VAlignC::Bottom) {
                let fh = f.asc + f.desc;
                if fh > h {
                    if f.valign == VAlignC::Bottom {
                        asc += fh - h;
                    }
                    h = fh;
                }
            }
        }
        let baseline = ifc.y + asc;
        self.hang(ifc, h);
        let off = ifc.off();
        for f in &mut frags {
            f.x += ifc.left + off;
            let base = match f.valign {
                VAlignC::Top => ifc.y + f.asc,
                VAlignC::Bottom => ifc.y + h - f.desc,
                _ => baseline + f.shift,
            };
            match &mut f.kind {
                FragKind::Text { .. } => {
                    f.y = base - f.font_asc;
                }
                FragKind::Box { .. } => {
                    let st = &f.style;
                    let top = st.bw(0) + st.padding[0].or0(ifc.bw);
                    let bot = st.bw(2) + st.padding[2].or0(ifc.bw);
                    f.h += top + bot;
                    f.y = base - f.font_asc - top;
                }
                FragKind::Atomic(a) => {
                    let top = base - f.asc;
                    f.y = top;
                    shift(a, f.x, top + a.m[0]);
                }
            }
        }
        ifc.lines.push(Line { frags, cut, y: ifc.y, h, baseline });
        ifc.y += h;
        ifc.x = 0.0;
        ifc.has_content = false;
        // Floats that did not fit beside the finished line go below it.
        let deferred = std::mem::take(&mut ifc.deferred);
        for mut c in deferred {
            self.layout_float(&mut c, ifc.bx, ifc.bw, ifc.cb_h, ifc.y, fl);
            ifc.oof.push(c);
        }
        self.new_band(ifc, fl);
    }

    /// The end of a line that is edited is a piece of text with nothing in it, for the caret to stand at.
    fn end_mark(&mut self, line: &mut Line, node: NodeId, st: &Rc<Style>, start: f32) {
        let (asc, desc, font_asc, font_desc) = self.metrics(st);
        let x = line.frags.last().map_or(start, |f| f.x + f.w);
        let kind = FragKind::Text { text: String::new(), font: self.font_for(st) };
        let style = st.clone();
        line.frags.push(Frag { x, y: line.baseline - font_asc, w: 0.0, h: font_asc + font_desc, style, node: Some(node), kind, asc, desc, shift: 0.0, font_asc, valign: VAlignC::Baseline, inside: None });
    }

    /// Boxes out of the flow start where they would have stood: in the line, or below it. `h` is its height.
    fn hang(&self, ifc: &mut Ifc, h: f32) {
        let start = ifc.left + ifc.off();
        for (i, x, after) in std::mem::take(&mut ifc.hang) {
            let c = &mut ifc.oof[i];
            let x = x.min(ifc.x);
            c.static_pos = match (c.style.in_line, ifc.rtl) {
                (true, false) => (start + x, ifc.y),
                (true, true) => (start + ifc.x - x, ifc.y),
                (false, rtl) => (if rtl { ifc.bx + ifc.bw } else { ifc.bx }, if after { ifc.y + h } else { ifc.y }),
            };
            c.anchor.part[0] = if ifc.rtl { 1.0 } else { 0.0 };
        }
    }

    /// The hyphen that may show at the end of the line does not, as the line does not end there.
    fn unhyphen(ifc: &mut Ifc) {
        if let Some(FragKind::Text { text, .. }) = ifc.frags.last_mut().map(|f| &mut f.kind) {
            if text.ends_with(SOFT) {
                text.pop();
            }
        }
    }

    /// How wide what follows the item `at` is, up to where a line may end. `ends` are the last two
    /// characters before that, and `open` the inline boxes that it is in.
    fn ahead(&mut self, items: &[Item], at: usize, mut ends: (Option<char>, Option<char>), open: &[Rc<Style>], within: &Style, cw: f32) -> f32 {
        let mut wide = 0.0;
        let mut open: Vec<&Rc<Style>> = open.iter().collect();
        // What is wider than the box does not fit anyway; and so many boxes are not looked through for a word.
        for item in items[at + 1..].iter().take(500) {
            if wide > cw {
                break;
            }
            match item {
                Item::Start(s, _) => {
                    wide += s.margin[3].or0(cw) + s.bw(3) + s.padding[3].or0(cw);
                    open.push(s);
                }
                Item::End => {
                    let Some(s) = open.pop() else { break };
                    wide += s.padding[1].or0(cw) + s.bw(1) + s.margin[1].or0(cw);
                }
                Item::Abs(_) => {}
                Item::Text(t, st, _) => {
                    let Some(c) = t.chars().next() else { continue };
                    let (wrap, (how, _)) = (wraps(st.white_space), splitting(st));
                    if c.is_ascii_whitespace() && (wrap || c == '\n') {
                        break;
                    }
                    if wraps(within.white_space) && ends.0.is_some_and(|a| crate::breaks::between(ends.1, a, c, how)) {
                        break;
                    }
                    let text = worded(t, st);
                    let some = if wrap {
                        let word = text.split(|c: char| c.is_ascii_whitespace()).next().unwrap_or("");
                        &word[..crate::breaks::first(word, how)]
                    } else {
                        text.split('\n').next().unwrap_or("")
                    };
                    let font = self.font_for(st);
                    wide += self.text_width(st, font, some);
                    if some.len() < text.len() {
                        break;
                    }
                    ends = crate::breaks::ending(some);
                }
                _ => break,
            }
        }
        wide
    }

    /// Text that is wider than a line, over as many as it needs: what is left of it at the end.
    #[allow(clippy::too_many_arguments)]
    fn spread_out<'t>(&mut self, ifc: &mut Ifc, fl: &mut Floats, mut s: &'t str, st: &Rc<Style>, node: Option<NodeId>, font: usize, m: (f32, f32, f32, f32)) -> &'t str {
        loop {
            // Many widths are added up here, each a little off.
            let room = ifc.room() + 0.05;
            // No more of a very long word is measured than a line needs.
            let mut some = 1024;
            let wide = loop {
                let end = (some..s.len()).find(|&i| s.is_char_boundary(i)).unwrap_or(s.len());
                let wide = self.fonts.widths(font, st.font_size, st.letter_spacing, &s[..end]);
                if end == s.len() || wide.iter().sum::<f32>() > room {
                    break wide;
                }
                some *= 4;
            };
            let (mut w, mut fits, mut to) = (0.0, 0.0, 0);
            for (((i, _), first), one) in s.char_indices().zip(crate::emoji::firsts(s)).zip(&wide) {
                if first {
                    // At least one character stands on each line.
                    if w > room && (to > 0 || ifc.has_content) {
                        break;
                    }
                    (fits, to) = (w, i);
                }
                w += one;
            }
            if w <= room || to == 0 && !ifc.has_content {
                return s;
            }
            if to > 0 {
                self.push_text(ifc, &s[..to], fits, st, node, font, m);
                ifc.last_space = false;
                ifc.trail_w = 0.0;
                s = &s[to..];
            }
            self.finish_line(ifc, fl, false);
        }
    }

    /// Make room for `w` on the current line, wrapping or moving below floats as needed.
    fn make_room(&mut self, ifc: &mut Ifc, fl: &mut Floats, w: f32, wrap: bool) {
        if wrap && ifc.has_content && ifc.x + w > ifc.right - ifc.left + 0.01 {
            self.finish_line(ifc, fl, false);
        }
        if !ifc.has_content {
            // Nothing on the line yet: if floats make it too narrow, move down past them.
            while ifc.x + w > ifc.right - ifc.left + 0.01 && (ifc.left > ifc.bx || ifc.right < ifc.bx + ifc.bw) {
                match fl.next_y(ifc.y) {
                    Some(ny) => {
                        ifc.y = ny;
                        self.new_band(ifc, fl);
                    }
                    None => break,
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_text(&mut self, ifc: &mut Ifc, s: &str, w: f32, st: &Rc<Style>, node: Option<NodeId>, font: usize, m: (f32, f32, f32, f32)) {
        if let Some(f) = ifc.frags.last_mut().filter(|_| s != "\t") {
            let same = matches!(&f.kind, FragKind::Text { font: ff, .. } if goes_on(f, *ff, ifc.x, st, node, font));
            if let FragKind::Text { text, .. } = &mut f.kind {
                if same {
                    text.push_str(s);
                    f.w += w;
                    ifc.x += w;
                    ifc.has_content = true;
                    return;
                }
            }
        }
        Self::unhyphen(ifc);
        let depth_shift = ifc.shift;
        ifc.frags.push(Frag {
            x: ifc.x,
            y: 0.0,
            w,
            h: m.2 + m.3,
            style: st.clone(),
            node,
            kind: FragKind::Text { text: s.to_string(), font },
            asc: m.0,
            desc: m.1,
            shift: depth_shift,
            font_asc: m.2,
            valign: VAlignC::Baseline,
            inside: ifc.inside.clone(),
        });
        ifc.x += w;
        ifc.has_content = true;
    }

    fn layout_inline(&mut self, b: &mut LBox, spec_h: Option<f32>, fl: &mut Floats) -> f32 {
        let st = b.style.clone();
        let mut items = Vec::new();
        flatten(std::mem::take(&mut b.children), &mut items);
        let sm = self.metrics(&st);
        let mut ifc = Ifc {
            frags: Vec::new(),
            x: st.text_indent.or0(b.w),
            y: b.y,
            left: b.x,
            right: b.x + b.w,
            has_content: false,
            last_space: true,
            trail_w: 0.0,
            open: Vec::new(),
            lines: Vec::new(),
            bx: b.x,
            bw: b.w,
            strut: (sm.0, sm.1),
            align: st.text_align,
            align_last: TextAlign::parse(st.word(crate::css::Prop::TextAlignLast)).unwrap_or(if st.text_align == TextAlign::Justify { TextAlign::Start } else { st.text_align }),
            ending: false,
            done: false,
            deferred: Vec::new(),
            oof: Vec::new(),
            hang: Vec::new(),
            rtl: st.rtl,
            cb_h: spec_h,
            shift: 0.0,
            inside: None,
            last: None,
            older: None,
        };
        self.new_band(&mut ifc, fl);
        // The styles of text on the first line, by the style it has on the others.
        let first_line = b.first_line.clone();
        let mut firsts: Vec<(Rc<Style>, Rc<Style>)> = Vec::new();

        // What an item may not be parted from: found before the items are used up.
        let mut open: Vec<Rc<Style>> = Vec::new();
        let mut tails = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            tails.push(match item {
                Item::Text(t, s, _) => match t.chars().next_back() {
                    Some(c) if !(c.is_ascii_whitespace() && (wraps(s.white_space) || c == '\n')) => self.ahead(&items, i, crate::breaks::ending(t), &open, &st, b.w),
                    _ => 0.0,
                },
                Item::Atomic(_) => self.ahead(&items, i, (Some(THING), None), &open, &st, b.w),
                Item::Start(s, _) => {
                    open.push(s.clone());
                    // Its edge goes to the next line with what it begins with.
                    if s.bw(3) + s.padding[3].or0(b.w) == 0.0 { 0.0 } else { self.ahead(&items, i, (None, None), &open, &st, b.w) }
                }
                Item::End => {
                    open.pop();
                    0.0
                }
                _ => 0.0,
            });
        }
        let within = wraps(st.white_space);

        for (item, tail) in items.into_iter().zip(tails) {
            match item {
                Item::Text(t, plain, node) => {
                    let ws = plain.white_space;
                    let wrap = wraps(ws);
                    let (how, anywhere) = splitting(&plain);
                    let (mut first, mut led) = (true, false);
                    let text = worded(&t, &plain);
                    let dress = |me: &mut Self, ts: &Rc<Style>| {
                        let font = me.font_for(ts);
                        (ts.clone(), font, me.metrics(ts), me.fonts.advance(font, ts.font_size, ' ') + ts.word_spacing + ts.letter_spacing)
                    };
                    let usual = dress(self, &plain);
                    // What the first line changes, where the text has it from the block and not from an element of its own.
                    let special = first_line.as_ref().filter(|_| ifc.lines.is_empty()).map(|fls| {
                        let found = firsts.iter().find(|f| Rc::ptr_eq(&f.0, &plain)).map(|f| f.1.clone());
                        let ts = found.unwrap_or_else(|| {
                            let mut s = (*plain).clone();
                            macro_rules! take {
                                ($($f:ident),*) => { $(if s.$f == st.$f { s.$f = fls.$f.clone(); })* };
                            }
                            take!(color, font_family, font_size, font_weight, italic, line_height, letter_spacing, word_spacing, decos, look);
                            let s = Rc::new(s);
                            firsts.push((plain.clone(), s.clone()));
                            s
                        });
                        dress(self, &ts)
                    });
                    let segs = segments(&text, ws);
                    // Text whose lines are not broken stays together.
                    let whole = if wrap || segs.len() < 2 {
                        0.0
                    } else {
                        segs.iter().take_while(|s| !matches!(s, Seg::Newline)).map(|s| match s {
                            Seg::Word(w) | Seg::Pre(w) => self.text_width(&usual.0, usual.1, w),
                            _ => usual.3,
                        }).sum::<f32>()
                    };
                    let count = segs.len();
                    // White space that takes room takes its first space along with the word before it.
                    let held: Vec<bool> = if ws == WhiteSpace::BreakSpaces { segs.iter().skip(1).map(|s| matches!(s, Seg::Pre(_))).collect() } else { Vec::new() };
                    for (nth, seg) in segs.into_iter().enumerate() {
                        let (mut ts, mut font, mut m, sw) = match &special {
                            Some(s) if ifc.lines.is_empty() => s.clone(),
                            _ => usual.clone(),
                        };
                        match seg {
                            Seg::Word(mut left) => while !left.is_empty() {
                                let (mut w, rest) = left.split_at(if wrap { crate::breaks::first(left, how) } else { left.len() });
                                let ends = ifc.ends_before(w.chars().next().unwrap_or(GLUE), if first { within } else { wrap }, how);
                                first = false;
                                if w == "\u{200B}" {
                                    // Nothing to see, so no line is there for it.
                                    (ifc.last, ifc.older) = (if wrap { None } else { ifc.last }, None);
                                    left = rest;
                                    continue;
                                }
                                let mut ww = self.text_width(&ts, font, w);
                                let near = self.joint(&ifc, w, &ts, node, font);
                                let mut lines = ifc.lines.len();
                                let after = if nth + 1 == count { tail } else if held.get(nth) == Some(&true) { sw } else { 0.0 };
                                let mut need = if whole > 0.0 && !std::mem::replace(&mut led, true) { whole + tail } else if rest.is_empty() { ww + near + after } else { ww + near };
                                if w.ends_with(SOFT) {
                                    // The hyphen shows, unless all of the word fits.
                                    let all = self.text_width(&ts, font, left) + near + after;
                                    need = if all <= ifc.room() { all } else { ww + near + self.fonts.measure(font, ts.font_size, &ts.hyphen()) };
                                }
                                self.make_room(&mut ifc, fl, need, ends);
                                // A word that did not fit the first line is not part of it.
                                if special.is_some() && !ifc.lines.is_empty() && !Rc::ptr_eq(&ts, &usual.0) {
                                    (ts, font, m, _) = usual.clone();
                                    ww = self.text_width(&ts, font, w);
                                    lines = usize::MAX;
                                }
                                if anywhere && ww + near > ifc.room() {
                                    w = self.spread_out(&mut ifc, fl, w, &ts, node, font, m);
                                    ww = self.text_width(&ts, font, w);
                                }
                                // On a line of its own it stands next to nothing.
                                ww += if ifc.lines.len() == lines { near } else { self.joint(&ifc, w, &ts, node, font) };
                                self.push_text(&mut ifc, w, ww, &ts, node, font, m);
                                ifc.last_space = false;
                                ifc.trail_w = 0.0;
                                (ifc.last, ifc.older) = crate::breaks::ending(w);
                                left = rest;
                            },
                            Seg::Space => {
                                first = false;
                                if !ifc.last_space && (ifc.has_content || !ifc.frags.is_empty()) {
                                    let sw = sw + self.joint(&ifc, " ", &ts, node, font);
                                    self.push_text(&mut ifc, " ", sw, &ts, node, font, m);
                                    ifc.last_space = true;
                                    ifc.trail_w = sw;
                                }
                                (ifc.last, ifc.older) = (if wrap { None } else { ifc.last.map(|_| GLUE) }, None);
                            }
                            Seg::Pre(p) => {
                                for run in p.split_inclusive('\t') {
                                    let spaces = run.trim_end_matches('\t');
                                    if ws == WhiteSpace::BreakSpaces {
                                        // Each takes room, and a line may end after any (Text 4, 3.1).
                                        for (k, _) in spaces.char_indices() {
                                            let ends = wrap && (k > 0 || ifc.last.is_none());
                                            self.make_room(&mut ifc, fl, sw, ends);
                                            self.push_text(&mut ifc, " ", sw, &ts, node, font, m);
                                        }
                                    } else if !spaces.is_empty() {
                                        let ww = self.text_width(&ts, font, spaces) + ts.word_spacing * spaces.len() as f32 + self.joint(&ifc, spaces, &ts, node, font);
                                        self.push_text(&mut ifc, spaces, ww, &ts, node, font, m);
                                    }
                                    if run.len() > spaces.len() {
                                        let to = self.tab(&ts, font, ifc.x);
                                        self.push_text(&mut ifc, "\t", to, &ts, node, font, m);
                                    }
                                }
                                ifc.last_space = false;
                                ifc.trail_w = 0.0;
                                first = false;
                                (ifc.last, ifc.older) = (if wrap { None } else { Some(GLUE) }, None);
                            }
                            Seg::Newline => {
                                Self::unhyphen(&mut ifc);
                                first = false;
                                ifc.trail_w = 0.0;
                                self.finish_line(&mut ifc, fl, true);
                            }
                        }
                    }
                }
                Item::Br(s, node) => {
                    Self::unhyphen(&mut ifc);
                    let start = ifc.left + ifc.off();
                    self.finish_line(&mut ifc, fl, true);
                    if let (Some(n), Some(line)) = (node, ifc.lines.last_mut()) {
                        self.end_mark(line, n, &s, start);
                    }
                    if s.clear != Clear::None {
                        ifc.y = ifc.y.max(fl.clear_y(s.clear));
                    }
                }
                Item::Start(s, node) => {
                    let m = self.metrics(&s);
                    let ml = s.margin[3].or0(b.w);
                    let edge = s.bw(3) + s.padding[3].or0(b.w);
                    if tail > 0.0 {
                        let ends = within && ifc.last.is_none();
                        self.make_room(&mut ifc, fl, ml + edge + tail, ends);
                    }
                    let parent_fs = ifc.open.last().map(|o| o.style.font_size).unwrap_or(st.font_size);
                    let own = match s.vertical_align {
                        VAlignC::Sub => parent_fs * 0.2,
                        VAlignC::Super => -parent_fs * 0.34,
                        VAlignC::Px(v) => -v,
                        VAlignC::Pct(p) => -(m.0 + m.1) * p / 100.0,
                        VAlignC::Middle => -(parent_fs * 0.25) + (m.2 - m.3) / 2.0,
                        _ => 0.0,
                    };
                    ifc.shift += own;
                    if s.contains_abs() {
                        ifc.inside = Some(Rc::new(Inside { style: s.clone(), around: ifc.inside.take() }));
                    }
                    ifc.open.push(Open { inside: ifc.inside.clone(), style: s, node, start_x: ifc.x + ml, frag_idx: ifc.frags.len(), left_edge: true, shift: ifc.shift, metrics: m });
                    ifc.x += ml + edge;
                    if ml + edge != 0.0 {
                        ifc.has_content = true;
                    }
                }
                Item::End => {
                    if let Some(o) = ifc.open.pop() {
                        ifc.inside = ifc.open.last().and_then(|p| p.inside.clone());
                        let s = o.style.clone();
                        let edge = s.padding[1].or0(b.w) + s.bw(1);
                        ifc.x += edge;
                        if edge != 0.0 {
                            ifc.has_content = true;
                        }
                        let own = o.shift - ifc.open.last().map(|p| p.shift).unwrap_or(0.0);
                        ifc.shift -= own;
                        let frag = Frag {
                            x: o.start_x,
                            y: 0.0,
                            w: ifc.x - o.start_x,
                            h: o.metrics.2 + o.metrics.3,
                            style: s.clone(),
                            node: o.node,
                            kind: FragKind::Box { left: o.left_edge, right: true },
                            asc: o.metrics.0,
                            desc: o.metrics.1,
                            shift: o.shift,
                            font_asc: o.metrics.2,
                            valign: VAlignC::Baseline,
                            inside: o.inside,
                        };
                        let idx = o.frag_idx.min(ifc.frags.len());
                        ifc.frags.insert(idx, frag);
                        ifc.x += s.margin[1].or0(b.w);
                    }
                }
                Item::Atomic(mut a) => {
                    let fw = self.shrink_width(&a, b.w);
                    let mut inner = Floats::new();
                    self.layout_block(&mut a, 0.0, b.w, spec_h, 0.0, &mut inner, fw);
                    let mw = a.w + a.hextra() + a.m[1] + a.m[3];
                    let mh = a.h + a.p[0] + a.p[2] + a.b[0] + a.b[2] + a.m[0] + a.m[2];
                    let ends = ifc.ends_before(THING, within, WordBreak::Normal);
                    self.make_room(&mut ifc, fl, mw + tail, ends);
                    Self::unhyphen(&mut ifc);
                    (ifc.last, ifc.older) = (Some(THING), None);
                    // Baseline: last line box of an inline-block, else the bottom margin edge.
                    let use_baseline = a.style.overflow == Overflow::Visible && !a.is_replaced();
                    let mut asc = match a.baseline {
                        Some(bl) if use_baseline => bl + a.m[0],
                        _ => mh,
                    };
                    let mut desc = mh - asc;
                    let va = a.style.vertical_align;
                    let mut shift_v = ifc.shift;
                    match va {
                        VAlignC::Middle => {
                            let xh = st.font_size * 0.5;
                            asc = mh / 2.0 + xh / 2.0;
                            desc = mh - asc;
                        }
                        VAlignC::Sub => shift_v += st.font_size * 0.2,
                        VAlignC::Super => shift_v -= st.font_size * 0.34,
                        VAlignC::Px(v) => shift_v -= v,
                        VAlignC::Pct(p) => shift_v -= (sm.0 + sm.1) * p / 100.0,
                        VAlignC::TextTop => {
                            asc = sm.2;
                            desc = mh - asc;
                        }
                        VAlignC::TextBottom => {
                            desc = sm.3;
                            asc = mh - desc;
                        }
                        _ => {}
                    }
                    let style = a.style.clone();
                    let node = a.node;
                    ifc.frags.push(Frag {
                        x: ifc.x,
                        y: 0.0,
                        w: mw,
                        h: mh,
                        style,
                        node,
                        kind: FragKind::Atomic(Box::new(a)),
                        asc,
                        desc,
                        shift: shift_v,
                        font_asc: 0.0,
                        valign: if matches!(va, VAlignC::Top | VAlignC::Bottom) { va } else { VAlignC::Baseline },
                        inside: ifc.inside.clone(),
                    });
                    ifc.x += mw;
                    ifc.has_content = true;
                    ifc.last_space = false;
                    ifc.trail_w = 0.0;
                }
                Item::Float(mut c) => {
                    c.inside = ifc.inside.clone();
                    // Measure first: does it fit beside what is already on this line?
                    let (mn, _) = self.intrinsic_outer(&c);
                    let need = match self.shrink_width(&c, b.w) {
                        Some(w) => w + self.px_hextra(&c.style, b.w) + c.style.margin[1].or0(b.w) + c.style.margin[3].or0(b.w),
                        None => mn,
                    };
                    if ifc.has_content && ifc.x + need > ifc.right - ifc.left + 0.01 {
                        ifc.deferred.push(c);
                    } else {
                        self.layout_float(&mut c, ifc.bx, ifc.bw, spec_h, ifc.y, fl);
                        ifc.oof.push(c);
                        self.new_band(&mut ifc, fl);
                    }
                }
                Item::Abs(mut c) => {
                    c.inside = ifc.inside.clone();
                    ifc.hang.push((ifc.oof.len(), ifc.x, ifc.has_content));
                    ifc.oof.push(c);
                }
            }
        }
        Self::unhyphen(&mut ifc);
        ifc.done = true;
        self.finish_line(&mut ifc, fl, false);
        let mut height = ifc.y - b.y;
        let edge = b.x + b.w;
        if let Some(n) = st.line_clamp.filter(|&n| n > 0 && ifc.lines.len() > n as usize) {
            // Only so many lines are shown, and the last says there was more.
            ifc.lines.truncate(n as usize);
            if let Some(l) = ifc.lines.last_mut() {
                self.ellipsis(l, edge, true);
                height = l.y + l.h - b.y;
            }
        } else if st.text_ellipsis && st.overflow_x != Overflow::Visible {
            for l in &mut ifc.lines {
                self.ellipsis(l, edge, false);
            }
        }
        b.baseline = ifc.lines.last().map(|l| l.baseline);
        b.lines = ifc.lines;
        b.children = ifc.oof;
        height
    }

    /// End a line with an ellipsis: always, or only if it runs past `edge`.
    fn ellipsis(&mut self, line: &mut Line, edge: f32, always: bool) {
        if !always && !line.frags.iter().any(|f| f.x + f.w > edge + 0.5) {
            return;
        }
        // What starts beyond the edge is not shown at all.
        line.frags.retain(|f| f.x < edge || matches!(f.kind, FragKind::Box { .. }));
        let Some(f) = line.frags.iter_mut().rev().find(|f| matches!(f.kind, FragKind::Text { .. })) else { return };
        let (size, room) = (f.style.font_size, edge - f.x);
        if let FragKind::Text { text, font } = &mut f.kind {
            let mut kept = text.trim_end().to_string();
            loop {
                let shown = format!("{kept}\u{2026}");
                let w = self.fonts.measure(*font, size, &shown);
                if w <= room || kept.is_empty() {
                    *text = shown;
                    f.w = w;
                    break;
                }
                let chars: Vec<char> = kept.chars().collect();
                kept = chars[..crate::emoji::before(&chars, chars.len())].iter().collect();
                kept.truncate(kept.trim_end().len());
            }
        }
    }

    // ── tables ──

    /// Column (min, max) widths and the border spacing.
    // ── positioning pass ──

    /// Apply relative offsets and lay out absolutely positioned descendants.
    /// `cb` is the padding box of the nearest positioned ancestor.
    fn finalize(&mut self, b: &mut LBox, cb: (f32, f32, f32, f32), parent_h: Option<f32>) {
        let st = b.style.clone();
        let mut cb = cb;
        if st.position == Position::Relative {
            let (dx, dy) = relative(&st, cb.2, parent_h.unwrap_or(0.0));
            shift(b, dx, dy);
        }
        if st.fx.moves() {
            // A plain move shifts the box itself; anything else is applied when it is painted.
            let bb = b.border_box();
            let m = st.fx.matrix(bb.2 - bb.0, bb.3 - bb.1);
            // Boxes that may be animated keep the matrix, so that it can change without a new layout.
            if !st.anim.any() && (0..4).all(|i| (m[i] - crate::effects::IDENTITY[i]).abs() < 1e-5) {
                shift(b, m[4], m[5]);
            } else {
                b.matrix = Some(Box::new(crate::effects::around(&m, bb.0, bb.1)));
                self.warped = true;
            }
        }
        let (outer_grid, outer_window) = (self.held.clone(), self.window);
        if st.contains_abs() || b.node == Some(usize::MAX) {
            self.held = b.held.clone().map(|g| (g, b.p));
            let pb = b.padding_box();
            cb = (pb.0, pb.1, pb.2 - pb.0, pb.3 - pb.1);
            if b.node == Some(usize::MAX) {
                cb = (0.0, 0.0, self.vw, self.vh.max(pb.3));
                cb.3 = self.vh;
            } else if st.contains_fixed() {
                self.window = Some(cb);
            }
        }
        // CSS 2, 9.4.3: a share of a height that follows from the content is no offset.
        let h = Some(b.h).filter(|_| !b.follows);
        let outer_area = self.table_area;
        let own = (b.x, b.y, b.x + b.w, b.y + b.h);
        if b.is_table() {
            self.table_area = own;
        }
        // Rows do not hold back the cells that stick: those go on to the end of the table.
        let area = if table_part(b.style.display) && b.style.display != Display::TableCell && b.style.display != Display::TableCaption { self.table_area } else { own };
        let mut children = std::mem::take(&mut b.children);
        // What inline boxes are moved by moves what is in them.
        for f in b.lines.iter_mut().flat_map(|l| &mut l.frags) {
            if let Some(i) = &f.inside {
                let (dx, dy) = i.moved(b.w, h.unwrap_or(0.0));
                (f.x, f.y) = (f.x + dx, f.y + dy);
                if let FragKind::Atomic(a) = &mut f.kind {
                    shift(a, dx, dy);
                }
            }
        }
        for c in &mut children {
            let (mut cb, mut by_lines) = (cb, true);
            if let Some(i) = &c.inside.clone() {
                by_lines = false;
                let (dx, dy) = i.moved(b.w, h.unwrap_or(0.0));
                shift(c, dx, dy);
                // CSS 2, 10.1: from where the inline box begins to where it ends.
                let mut pieces = b.lines.iter().flat_map(|l| &l.frags).filter(|f| matches!(f.kind, FragKind::Box { .. }) && f.inside.as_ref().is_some_and(|o| Rc::ptr_eq(o, i)));
                let (x, y) = c.static_pos;
                cb = pieces.next().map_or((x, y, 0.0, 0.0), |first| {
                    let last = pieces.last().unwrap_or(first);
                    let edge = [0, 1, 2, 3].map(|side| i.style.bw(side));
                    let (x, y) = (first.x + edge[3], first.y + edge[0]);
                    (x, y, (last.x + last.w - edge[1] - x).max(0.0), (last.y + last.h - edge[2] - y).max(0.0))
                });
            }
            if c.style.position == Position::Sticky {
                // It stays where the flow put it; scrolling may hold it back, inside its parent.
                crate::scroll::pin(c, area);
            }
            if c.style.is_abs() {
                let ccb = match &self.held {
                    _ if c.style.position == Position::Fixed => self.window.unwrap_or((0.0, 0.0, self.vw, self.vh)),
                    // However deep it is in a grid, its lines are those of that grid (Grid 1, 9).
                    Some((g, p)) if by_lines => {
                        let [x, y] = g.area(&c.style.grid_place, p, [cb.2, cb.3]);
                        (cb.0 + x.0, cb.1 + y.0, x.1 - x.0, y.1 - y.0)
                    }
                    _ => cb,
                };
                self.layout_abs(c, ccb);
            }
            self.finalize(c, cb, h);
        }
        self.table_area = outer_area;
        b.children = children;
        let mut lines = std::mem::take(&mut b.lines);
        for l in &mut lines {
            for f in &mut l.frags {
                if let FragKind::Atomic(a) = &mut f.kind {
                    if a.style.position == Position::Sticky {
                        crate::scroll::pin(a, area);
                    }
                    self.finalize(a, cb, h);
                }
            }
        }
        b.lines = lines;
        (self.held, self.window) = (outer_grid, outer_window);
    }

    fn layout_abs(&mut self, c: &mut LBox, cb: (f32, f32, f32, f32)) {
        let st = c.style.clone();
        let (cbx, cby, cbw, cbh) = cb;
        let left = st.offset[3].resolve(cbw);
        let right = st.offset[1].resolve(cbw);
        let top = st.offset[0].resolve(cbh);
        let bottom = st.offset[2].resolve(cbh);
        let hx = self.px_hextra(&st, cbw);
        let vx = self.px_vextra(&st, cbw);
        let (ml, mr) = (st.margin[3].or0(cbw), st.margin[1].or0(cbw));
        let (mt, mb) = (st.margin[0].or0(cbw), st.margin[2].or0(cbw));

        // Align 3, 4.1: between its edges it goes where it says, and is then no larger than what is in it.
        let around = self.held.as_ref().is_some_and(|(h, _)| h.rtl);
        let hows = [(st.justify_self, st.safety[5] == 1), (st.align_self, st.safety[2] == 1)];
        let moved = hows.map(|(how, _)| !matches!(how, Align::Auto | Align::Normal | Align::Stretch));
        // Where it starts, with so much room free between its edges and from there on in all: it
        // keeps within what it is placed against, if it fits in that.
        let put = |a: usize, free: f32, from: f32, most: f32| {
            let (how, safe) = hows[a];
            let flip = a == 0 && around;
            let part = if safe && free < 0.0 { 0.0 } else { grid::lead(how, a, flip, st.rtl) };
            let at = from + free * if flip { 1.0 - part } else { part };
            match (safe, flip) {
                (true, _) => at,
                (_, false) => at.min(most).max(0.0),
                _ => at.max(0.0).min(most),
            }
        };
        let mut fw = None;
        if !c.is_replaced() && !c.is_table() {
            let w = match self.spec_width(c, cbw).or_else(|| self.by_content(c, st.width, cbw)).or_else(|| self.shaped_width(c, cbw, Some(cbh))) {
                Some(w) => w,
                None => match (left, right) {
                    (Some(l), Some(r)) if !moved[0] => cbw - l - r - hx - ml - mr,
                    _ => {
                        let (mn, mx) = self.intrinsic_content(c);
                        let avail = cbw - left.unwrap_or(0.0) - right.unwrap_or(0.0) - hx - ml - mr;
                        mx.min(avail.max(mn))
                    }
                },
            };
            fw = Some(self.limit_w(c, w, cbw));
        }
        if st.height.is_auto() && !c.is_replaced() && !moved[1] {
            if let (Some(t), Some(bo)) = (top, bottom) {
                let (least, most) = self.limits_h(&st, cbw, Some(cbh));
                c.forced_h = Some((cbh - t - bo - vx - mt - mb).max(0.0).clamp(least, most));
            }
        }
        let static_pos = c.static_pos;
        let mut fl = Floats::new();
        self.layout_block(c, 0.0, cbw, Some(cbh), 0.0, &mut fl, fw);
        let bw = c.w + c.hextra();
        let bh = c.h + c.p[0] + c.p[2] + c.b[0] + c.b[2];
        // How much of its margin box is before its static position. One that is not to stick out at
        // the start of its room starts there if it is too large for it.
        let anchor = c.anchor;
        let held = |a: usize, size: f32| match anchor.room[a] {
            Some(room) if size > room => anchor.part[a] * room,
            _ => anchor.part[a] * size,
        };
        // After layout the border box sits at (ml, 0).
        let x = match (left, right) {
            (Some(l), Some(r)) => {
                let (la, ra) = (st.margin[3].is_auto(), st.margin[1].is_auto());
                let free = cbw - l - r - bw;
                let sized = moved[0] || !st.width.is_auto();
                if la && ra && sized {
                    cbx + l + (free / 2.0).max(0.0)
                } else if la && sized {
                    cbx + l + free - mr
                } else if moved[0] && !la && !ra {
                    cbx + ml + put(0, free - ml - mr, l, cbw - ml - mr - bw)
                } else if around {
                    // CSS 2, 10.3.7: of both edges the one at the end gives way.
                    cbx + cbw - r - mr - bw
                } else {
                    cbx + l + ml
                }
            }
            (Some(l), None) => cbx + l + ml,
            (None, Some(r)) => cbx + cbw - r - mr - bw,
            (None, None) => static_pos.0 - held(0, bw + ml + mr) + ml,
        };
        let y = match (top, bottom) {
            (Some(t), Some(bo)) => {
                let (ta, ba) = (st.margin[0].is_auto(), st.margin[2].is_auto());
                let free = cbh - t - bo - bh;
                if ta && ba && (moved[1] || !st.height.is_auto()) {
                    cby + t + (free / 2.0).max(0.0)
                } else if moved[1] && !ta && !ba {
                    cby + mt + put(1, free - mt - mb, t, cbh - mt - mb - bh)
                } else {
                    cby + t + mt
                }
            }
            (Some(t), None) => cby + t + mt,
            (None, Some(bo)) => cby + cbh - bo - mb - bh,
            (None, None) => static_pos.1 - held(1, bh + mt + mb) + mt,
        };
        shift(c, x - c.m[3], y);
        c.forced_h = None;
    }
}

/// A hyphen that shows only where a line ends at it: laid out text has it at its end, or it does not show.
pub const SOFT: char = '\u{AD}';
/// Nothing, but a line may end at it.
const BREAK: char = '\u{200B}';
/// Stands for a picture or another box in a line: lines end beside it as beside a Chinese character.
const THING: char = '\u{6F22}';
/// Stands for a space at which no line may end.
const GLUE: char = '\u{2060}';

fn wraps(ws: WhiteSpace) -> bool {
    ws.wraps()
}

/// How lines may end within the words of a text: by which rules, and whether anywhere if all else fails.
fn splitting(st: &Style) -> (WordBreak, bool) {
    let how = if st.word_break == WordBreak::BreakWord { WordBreak::Normal } else { st.word_break };
    (how, wraps(st.white_space) && (st.overflow_wrap != OverflowWrap::Normal || st.word_break == WordBreak::BreakWord))
}

#[derive(Default)]
struct Intr {
    /// The last two characters, if the line may not end after them for another reason.
    last: Option<char>,
    older: Option<char>,
    min: f32,
    max: f32,
    line: f32,
    /// How much of the line is floats.
    floats: f32,
    word: f32,
    pending_space: f32,
    started: bool,
}
impl Intr {
    fn add(&mut self, w: f32) {
        if w == 0.0 {
            return;
        }
        self.line += self.pending_space + w;
        self.pending_space = 0.0;
        self.word += w;
        self.min = self.min.max(self.word);
        self.started = true;
    }
    /// The margin, border and padding at an end of an inline box: spaces are taken away across it.
    fn edge(&mut self, w: f32) {
        self.line += w;
        self.word += w;
        self.min = self.min.max(self.word);
    }
    /// Is this character the first on a line, or could be?
    fn meet(&mut self, c: char, wrap: bool, how: WordBreak) {
        if wrap && self.last.is_none_or(|a| crate::breaks::between(self.older, a, c, how)) {
            self.break_op();
        }
    }
    /// Text of which a line needs to hold no more than `least`.
    fn add_loose(&mut self, w: f32, by: f32, least: f32) {
        self.line += self.pending_space + w + by;
        self.pending_space = 0.0;
        self.word = least;
        self.min = self.min.max(least);
        self.started = true;
    }
    /// Text that stands closer or further, by so much, from what is before it on the same line.
    fn add_near(&mut self, w: f32, by: f32) {
        self.add(w);
        self.line += by;
    }
    fn space(&mut self, w: f32, wrap: bool) {
        if !self.started {
            return;
        }
        if wrap {
            self.word = 0.0;
        } else if self.pending_space == 0.0 {
            self.word += w;
        }
        if self.pending_space == 0.0 {
            self.pending_space = w;
        }
    }
    fn break_op(&mut self) {
        self.word = 0.0;
    }
    fn end_line(&mut self) {
        self.max = self.max.max(self.line);
        (self.line, self.floats) = (0.0, 0.0);
        self.word = 0.0;
        self.pending_space = 0.0;
        self.started = false;
        (self.last, self.older) = (None, None);
    }
}

/// Lowest point of any box, for the scrollable document height.
pub fn extent(b: &LBox) -> f32 {
    let mut bottom = b.border_box().3 + b.m[2].max(0.0);
    if b.style.overflow_y != Overflow::Visible {
        return bottom;
    }
    for c in &b.children {
        bottom = bottom.max(extent(c));
    }
    for l in &b.lines {
        bottom = bottom.max(l.y + l.h);
        for f in &l.frags {
            if let FragKind::Atomic(a) = &f.kind {
                bottom = bottom.max(extent(a));
            }
        }
    }
    bottom
}

/// Where a node was laid out: its border box and padding box as (left, top, right, bottom), in
/// document coordinates. An inline element's box is the union of its pieces on every line.
pub fn rect_of(root: &LBox, dom: &Dom, node: NodeId) -> Option<[(f32, f32, f32, f32); 2]> {
    let rects = laid_rect_of(root, dom, node)?;
    if !root.warped {
        return Some(rects);
    }
    // Transforms on the box and on those around it move where it shows.
    fn matrices(b: &LBox, wanted: &crate::map::HashSet<NodeId>, node: NodeId, m: crate::effects::Matrix) -> Option<crate::effects::Matrix> {
        let m = b.matrix.as_ref().map_or(m, |own| crate::effects::mul(&m, own));
        if b.node == Some(node) || b.lines.iter().any(|l| l.frags.iter().any(|f| f.node == Some(node))) {
            return Some(m);
        }
        if b.node.is_some_and(|n| n != usize::MAX && !wanted.contains(&n)) {
            return None;
        }
        let atoms = b.lines.iter().flat_map(|l| &l.frags).filter_map(|f| if let FragKind::Atomic(a) = &f.kind { Some(&**a) } else { None });
        b.children.iter().chain(atoms).find_map(|c| matrices(c, wanted, node, m))
    }
    let mut wanted = crate::map::HashSet::default();
    let mut cur = Some(node);
    while let Some(n) = cur {
        wanted.insert(n);
        cur = dom.up(n);
    }
    let m = matrices(root, &wanted, node, crate::effects::IDENTITY).unwrap_or(crate::effects::IDENTITY);
    Some(if m == crate::effects::IDENTITY { rects } else { rects.map(|r| crate::effects::map_rect(&m, r)) })
}

fn laid_rect_of(root: &LBox, dom: &Dom, node: NodeId) -> Option<[(f32, f32, f32, f32); 2]> {
    fn find<'a>(b: &'a LBox, node: NodeId) -> Option<&'a LBox> {
        if b.node == Some(node) {
            return Some(b);
        }
        for l in &b.lines {
            for f in &l.frags {
                if let FragKind::Atomic(a) = &f.kind {
                    if let Some(hit) = find(a, node) {
                        return Some(hit);
                    }
                }
            }
        }
        b.children.iter().find_map(|c| find(c, node))
    }
    fn pieces(b: &LBox, inside: &dyn Fn(NodeId) -> bool, out: &mut Option<(f32, f32, f32, f32)>) {
        let mut add = |r: (f32, f32, f32, f32)| {
            *out = Some(match *out {
                Some(o) => (o.0.min(r.0), o.1.min(r.1), o.2.max(r.2), o.3.max(r.3)),
                None => r,
            });
        };
        if b.node.is_some_and(inside) {
            add(b.border_box());
        }
        for l in &b.lines {
            for f in &l.frags {
                if f.node.is_some_and(inside) {
                    add((f.x, f.y, f.x + f.w, f.y + f.h));
                }
            }
        }
        for l in &b.lines {
            for f in &l.frags {
                if let FragKind::Atomic(a) = &f.kind {
                    pieces(a, inside, out);
                }
            }
        }
        for c in &b.children {
            pieces(c, inside, out);
        }
    }
    if let Some(b) = find(root, node) {
        if !matches!(b.kind, Kind::Text(_)) {
            return Some([b.border_box(), b.padding_box()]);
        }
    }
    let inside = |n: NodeId| {
        // The root's marker box has no DOM node behind it.
        let mut cur = Some(n).filter(|&n| n < dom.nodes.len());
        while let Some(c) = cur {
            if c == node {
                return true;
            }
            cur = dom.up(c);
        }
        false
    };
    let mut own = Vec::new();
    inline_rects(root, dom, node, &mut own);
    if let Some(first) = own.first().copied() {
        let r = own.iter().fold(first, |o, r| (o.0.min(r.0), o.1.min(r.1), o.2.max(r.2), o.3.max(r.3)));
        return Some([r, r]);
    }
    let mut out = None;
    pieces(root, &inside, &mut out);
    out.map(|r| [r, r])
}

/// The pieces of an inline box, one for each line it is on, and the blocks that stand between them.
pub fn inline_rects(b: &LBox, dom: &Dom, node: NodeId, out: &mut Vec<Rect>) {
    for f in b.lines.iter().flat_map(|l| &l.frags) {
        match &f.kind {
            FragKind::Box { .. } if f.node == Some(node) => out.push((f.x, f.y, f.x + f.w, f.y + f.h)),
            FragKind::Atomic(a) if a.node.is_none_or(|n| n >= dom.nodes.len() || !dom.holds(node, Some(n))) => inline_rects(a, dom, node, out),
            _ => {}
        }
    }
    for c in &b.children {
        if c.node.is_some_and(|n| n < dom.nodes.len() && dom.holds(node, Some(n))) {
            if !c.style.is_abs() && c.style.float == Float::None {
                out.push(c.border_box());
            }
        } else {
            inline_rects(c, dom, node, out);
        }
    }
}

/// The element under a point in document space, taking boxes in the reverse of the order they are
/// painted in. `scroll` is how far the page is scrolled, which moves fixed boxes.
pub fn hit(root: &LBox, x: f32, y: f32, scroll: f32) -> Option<NodeId> {
    hit_layer(root, x, y, scroll, true, false)
}

/// A box painted as a layer, with the layers inside it.
fn hit_layer(b: &LBox, x: f32, mut y: f32, scroll: f32, real: bool, fixed: bool) -> Option<NodeId> {
    let mut fixed = fixed;
    if b.style.position == Position::Fixed && !fixed {
        y -= scroll;
        fixed = true;
    }
    fixed |= b.style.contains_fixed();
    let (mut x, mut y) = (x, y);
    if let Some(m) = &b.matrix {
        (x, y) = crate::effects::apply(&crate::effects::invert(m)?, x, y);
    }
    let bb = b.border_box();
    let within = x >= bb.0 && x < bb.2 && y >= bb.1 && y < bb.3;
    let shows = |r: Option<Rect>| r.is_none_or(|r| x >= r.0 && x < r.2 && y >= r.1 && y < r.3);
    let inside = shows(clip_box(b));
    let mut above = if real { layers(b) } else { Vec::new() };
    above.retain(|(p, cut)| shows(*cut) && (inside || !cuts(b, p)));
    let split = above.partition_point(|p| p.0.style.z_index.unwrap_or(0) < 0);
    above[split..]
        .iter()
        .rev()
        .find_map(|p| hit_layer(p.0, x, y, scroll, true, fixed))
        .or_else(|| if inside { hit_flow(b, x, y, scroll, fixed) } else { None })
        .or_else(|| above[..split].iter().rev().find_map(|p| hit_layer(p.0, x, y, scroll, true, fixed)))
        .or_else(|| (within && b.style.pointer_events && b.style.visibility == Visibility::Visible).then_some(b.node).flatten().filter(|&n| n != usize::MAX))
}

/// What a box holds in the normal flow: text first, then floats and blocks.
fn hit_flow(b: &LBox, x: f32, y: f32, scroll: f32, fixed: bool) -> Option<NodeId> {
    if b.style.veils() {
        return None;
    }
    for l in b.lines.iter().rev() {
        for f in l.frags.iter().rev() {
            if let FragKind::Atomic(a) = &f.kind {
                if !a.style.layered() {
                    if let Some(n) = hit_layer(a, x, y, scroll, false, fixed) {
                        return Some(n);
                    }
                }
            } else if f.node.is_some() && f.style.pointer_events && f.style.visibility == Visibility::Visible && x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h.max(l.h.min(1.0)) {
                return f.node;
            }
        }
    }
    let kids = || b.children.iter().rev().filter(|c| !c.style.layered());
    let floats = kids().filter(|c| c.style.float != Float::None);
    let blocks = kids().filter(|c| c.style.float == Float::None);
    floats.chain(blocks).find_map(|c| hit_layer(c, x, y, scroll, false, fixed))
}

/// Document-space top of the box generated for `node`, if it has one.
pub fn find_y(b: &LBox, node: NodeId) -> Option<f32> {
    if b.node == Some(node) {
        return Some(b.border_box().1);
    }
    for l in &b.lines {
        for f in &l.frags {
            if f.node == Some(node) {
                return Some(l.y);
            }
            if let FragKind::Atomic(a) = &f.kind {
                if let Some(y) = find_y(a, node) {
                    return Some(y);
                }
            }
        }
    }
    b.children.iter().find_map(|c| find_y(c, node))
}
/// Human-readable dump of the box tree, for debugging layout.
pub fn dump(b: &LBox, dom: &Dom, depth: usize, out: &mut String) {
    use std::fmt::Write;
    let name = match b.node.filter(|&n| n != usize::MAX).and_then(|n| dom.element(n)) {
        Some(e) => {
            let mut s = e.tag.clone();
            if let Some(id) = &e.id {
                s.push('#');
                s.push_str(id);
            }
            for c in &e.classes {
                s.push('.');
                s.push_str(c);
            }
            s
        }
        None => "(anon)".to_string(),
    };
    let bb = b.border_box();
    let _ = writeln!(
        out,
        "{:indent$}{name} [{:?}{}{}] border-box ({:.1},{:.1}) {:.1}x{:.1} content {:.1}x{:.1} margin {:?}",
        "",
        b.style.display,
        if b.style.float != Float::None { " float" } else { "" },
        if b.style.is_positioned() { " positioned" } else { "" },
        bb.0,
        bb.1,
        bb.2 - bb.0,
        bb.3 - bb.1,
        b.w,
        b.h,
        b.m,
        indent = depth * 2
    );
    for l in &b.lines {
        let _ = writeln!(out, "{:indent$}line y={:.1} h={:.1} baseline={:.1}", "", l.y, l.h, l.baseline, indent = depth * 2 + 2);
        for f in &l.frags {
            match &f.kind {
                FragKind::Text { text, .. } => {
                    let _ = writeln!(out, "{:indent$}text ({:.1},{:.1}) {:.1}x{:.1} {:?}", "", f.x, f.y, f.w, f.h, text, indent = depth * 2 + 4);
                }
                FragKind::Box { .. } => {
                    let _ = writeln!(out, "{:indent$}inline-box ({:.1},{:.1}) {:.1}x{:.1}", "", f.x, f.y, f.w, f.h, indent = depth * 2 + 4);
                }
                FragKind::Atomic(a) => dump(a, dom, depth + 2, out),
            }
        }
    }
    for c in &b.children {
        dump(c, dom, depth + 1, out);
    }
}

#[cfg(test)]
mod tests {
    use crate::paint::shots::*;

    #[test]
    fn an_empty_box_below_floats_holds_open_what_it_is_in() {
        // The old way to keep floats inside a box.
        let s = shot("<style>.c::after { content: ''; display: block; clear: both }</style><div class=c style='background:#f00'><div style='float:left;width:10px;height:30px'></div></div>");
        assert_eq!(s.bounds(RED), Some((0, 0, 400, 30)));
    }

    #[test]
    fn text_that_runs_from_the_right_starts_there() {
        let s = shot("<div dir=rtl style='width:200px;line-height:0'><div style='width:50px;height:10px;background:#f00'></div><span style='display:inline-block;width:20px;height:10px;background:#00f'></span><div style='width:30px;height:10px;background:#0f0'></div></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((150, 0, 50, 10)), Some((180, 10, 20, 10))));
        assert_eq!(s.bounds(LIME), Some((170, 20, 30, 10)));
        // `text-align` may still say something else.
        let s = shot("<div style='width:200px;direction:rtl;text-align:left'><span style='display:inline-block;width:20px;height:10px;background:#f00'></span></div><div style='width:200px;direction:rtl;text-align:end'><span style='display:inline-block;width:20px;height:10px;background:#00f'></span></div>");
        assert_eq!((s.bounds(RED).map(|b| b.0), s.bounds(BLUE).map(|b| b.0)), (Some(0), Some(0)));
    }

    #[test]
    fn a_share_of_a_height_that_follows_from_the_content_is_no_offset() {
        let y = |style: &str| shot(&format!("<div style='{style}'><div style='position:relative;top:50%;width:10px;height:20px;background:#f00'></div></div>")).bounds(RED).unwrap().1;
        assert_eq!((y("height:100px"), y(""), y("min-height:100px")), (50, 0, 0));
        // An item that is stretched has a height, one that is not has none.
        let item = |style: &str| shot(&format!("<div style='display:flex;height:100px'><div style='{style}'><div style='position:relative;top:50%;width:10px;height:20px;background:#f00'></div></div></div>")).bounds(RED).unwrap().1;
        assert_eq!((item(""), item("align-self:flex-start")), (50, 0));
    }

    #[test]
    fn a_button_is_as_wide_as_what_is_in_it() {
        // Whatever its `display`, and it can be centred.
        for display in ["block", "flex", "grid"] {
            let s = shot(&format!("<button style='display:{display};margin:0 auto;border:0;padding:0;height:20px;background:#f00'><div style='width:100px'></div></button>"));
            assert_eq!(s.bounds(RED), Some((150, 0, 100, 20)), "{display}");
        }
    }

    #[test]
    fn spaces_that_are_not_seen_take_no_width() {
        let wide = |inside: &str| shot(&format!("<div style='float:left;height:10px;background:#f00;font:20px Arial'>{inside}</div>")).bounds(RED).unwrap().2;
        let (float, block) = ("<i style='float:left;width:20px'></i>", "<i style='display:inline-block;width:20px'></i>");
        assert_eq!(wide(&format!(" {float} {float} ")), 40);
        assert_eq!(wide(&format!(" <span style='padding:0 5px'> {block} </span> ")), 30);
        assert!(wide(&format!("{block} {block}")) > 40);
    }

    #[test]
    fn an_anonymous_box_hands_on_the_height_it_is_in() {
        let s = shot("<div style='height:80px'><div></div><span style='display:inline-block;width:10px;height:50%;background:#f00'></span></div>");
        assert_eq!(s.bounds(RED), Some((0, 0, 10, 40)));
    }

    /// Where a colour is found in a page: (left, top, width, height) of the pixels painted exactly so.
    #[track_caller]
    fn place(html: &str, c: Rgb) -> (usize, usize, usize, usize) {
        shot(html).bounds(c).expect("the colour is nowhere")
    }

    #[test]
    fn blocks_stack_and_fill_the_width() {
        let s = shot("<div style='height:50px;background:#f00'></div><div style='height:30px;background:#00f'></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 400, 50)), Some((0, 50, 400, 30))));
        // A box as tall as what it holds, and no taller.
        let s = shot("<div style='background:#f00'><div style='height:20px'></div><div style='height:25px'></div></div>");
        assert_eq!(s.bounds(RED), Some((0, 0, 400, 45)));
        // Widths: fixed, a share of the container, and limited from above and below.
        assert_eq!(place("<div style='width:100px;height:10px;background:#f00'></div>", RED), (0, 0, 100, 10));
        assert_eq!(place("<div style='width:50%;height:10px;background:#f00'></div>", RED), (0, 0, 200, 10));
        assert_eq!(place("<div style='width:300px;max-width:100px;height:10px;background:#f00'></div>", RED), (0, 0, 100, 10));
        assert_eq!(place("<div style='width:50px;min-width:100px;height:10px;background:#f00'></div>", RED), (0, 0, 100, 10));
        // The least width wins over the most.
        assert_eq!(place("<div style='width:50px;min-width:100px;max-width:80px;height:10px;background:#f00'></div>", RED), (0, 0, 100, 10));
        assert_eq!(place("<div style='height:10px;min-height:40px;max-height:20px;background:#f00'></div>", RED), (0, 0, 400, 40));
        assert_eq!(place("<div style='height:100px;max-height:20px;background:#f00'></div>", RED), (0, 0, 400, 20));
        // Padding and border are added to the width, unless the box is sized by its border.
        assert_eq!(place("<div style='width:100px;height:10px;padding:5px 10px;border:5px solid #f00;background:#f00'></div>", RED), (0, 0, 130, 30));
        assert_eq!(place("<div style='box-sizing:border-box;width:100px;height:40px;padding:5px 10px;border:5px solid #f00;background:#f00'></div>", RED), (0, 0, 100, 40));
        // With no width given the margins, border and padding come off the room there is.
        assert_eq!(place("<div style='margin:0 30px 0 20px;padding:0 10px;height:10px;background:#f00'></div>", RED), (20, 0, 350, 10));
        // Margins set to auto share what is left: both centre the box, one pushes it aside.
        assert_eq!(place("<div style='width:100px;margin:0 auto;height:10px;background:#f00'></div>", RED), (150, 0, 100, 10));
        assert_eq!(place("<div style='width:100px;margin-left:auto;height:10px;background:#f00'></div>", RED), (300, 0, 100, 10));
        // Percentages of padding and margin are of the container's width, top and bottom as well.
        assert_eq!(place("<div style='width:200px'><div style='margin-left:25%;padding-top:5%;background:#f00'></div></div>", RED), (50, 0, 150, 10));
        assert_eq!(place("<div style='width:200px;padding-top:1px'><div style='margin-top:10%;height:10px;background:#f00'></div></div>", RED), (0, 21, 200, 10));
        // A percentage height needs a height to be a percentage of.
        assert_eq!(place("<div style='height:200px'><div style='height:25%;background:#f00'></div></div>", RED), (0, 0, 400, 50));
        assert_eq!(shot("<div><div style='height:25%;background:#f00'></div></div>").bounds(RED), None);
        // An aspect ratio gives the height that is not otherwise known.
        assert_eq!(place("<div style='width:100px;aspect-ratio:2/1;background:#f00'></div>", RED), (0, 0, 100, 50));
        assert_eq!(place("<div style='width:100px;aspect-ratio:1;background:#f00'></div>", RED), (0, 0, 100, 100));
    }

    #[test]
    fn margins_between_blocks_collapse() {
        // Of two that meet, the larger is kept.
        let two = |a: &str, b: &str| shot(&format!("<div style='height:50px;background:#f00;margin-bottom:{a}'></div><div style='height:50px;background:#00f;margin-top:{b}'></div>")).bounds(BLUE).unwrap().1;
        assert_eq!((two("30px", "20px"), two("20px", "30px"), two("30px", "30px"), two("0", "0")), (80, 80, 80, 50));
        // A negative one is taken from the positive; of two negatives, the more negative.
        assert_eq!((two("30px", "-10px"), two("-10px", "-20px")), (70, 30));
        // A first child's top margin joins its parent's, and moves the parent.
        let s = shot("<div style='background:#0f0'><div style='margin-top:40px;height:20px;background:#f00'></div></div>");
        assert_eq!((s.bounds(RED), s.bounds(LIME)), (Some((0, 40, 400, 20)), None));
        // And a last child's bottom margin its parent's bottom.
        let s = shot("<div><div style='margin-bottom:40px;height:20px;background:#f00'></div></div><div style='height:10px;background:#00f'></div>");
        assert_eq!(s.bounds(BLUE), Some((0, 60, 400, 10)));
        // Padding, a border, or a new formatting context keeps them apart.
        for keep in ["padding-top:1px", "border-top:1px solid #0f0", "overflow:hidden"] {
            let s = shot(&format!("<div style='background:#0f0;{keep}'><div style='margin-top:40px;height:20px;background:#f00'></div></div>"));
            assert_eq!(s.bounds(LIME).map(|b| b.1), Some(0), "{keep}");
        }
        // An empty block's own margins collapse through it.
        let s = shot("<div style='height:10px;background:#f00'></div><div style='margin:20px 0 30px'></div><div style='height:10px;background:#00f'></div>");
        assert_eq!(s.bounds(BLUE), Some((0, 40, 400, 10)));
        // Margins of floats and of placed boxes do not collapse.
        let s = shot("<div style='height:10px;margin-bottom:20px;background:#f00'></div><div style='float:left;margin-top:20px;width:10px;height:10px;background:#00f'></div>");
        assert_eq!(s.bounds(BLUE), Some((0, 50, 10, 10)));
        // Margins to the sides never collapse.
        let s = shot("<div style='font-size:0'><span style='display:inline-block;width:50px;height:10px;margin-right:20px;background:#f00'></span><span style='display:inline-block;width:50px;height:10px;margin-left:30px;background:#00f'></span></div>");
        assert_eq!(s.bounds(BLUE), Some((100, 0, 50, 10)));
    }

    #[test]
    fn floats_go_to_the_side_and_the_rest_flows_round() {
        let s = shot("<div style='float:left;width:100px;height:50px;background:#f00'></div><div style='float:right;width:60px;height:50px;background:#00f'></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 100, 50)), Some((340, 0, 60, 50))));
        // Floats line up side by side, and go below when there is no room.
        let s = shot("<div style='float:left;width:250px;height:50px;background:#f00'></div><div style='float:left;width:100px;height:30px;background:#00f'></div><div style='float:left;width:100px;height:20px;background:#0f0'></div>");
        assert_eq!((s.bounds(BLUE), s.bounds(LIME)), (Some((250, 0, 100, 30)), Some((250, 30, 100, 20))));
        // A block after a float starts under nothing: its box is behind the float, its lines are shortened.
        let s = shot("<div style='float:left;width:100px;height:50px;background:#f00'></div><div style='height:80px;background:#00f'></div>");
        s.is(&[(50, 25, RED), (150, 25, BLUE), (50, 65, BLUE)]);
        let s = shot("<div style='float:left;width:100px;height:50px'></div><div style='font:20px/20px sans-serif'><span style='display:inline-block;width:30px;height:10px;background:#00f'></span></div>");
        assert_eq!(s.bounds(BLUE).map(|b| b.0), Some(100));
        // clear puts a block below the floats on that side.
        let below = |clear: &str| shot(&format!("<div style='float:left;width:100px;height:50px'></div><div style='float:right;width:100px;height:80px'></div><div style='clear:{clear};height:10px;background:#00f'></div>")).bounds(BLUE).unwrap().1;
        assert_eq!((below("none"), below("left"), below("right"), below("both")), (0, 50, 80, 80));
        // A float is as wide as what it holds; a parent does not grow to hold its floats unless it is a root for them.
        let s = shot("<div style='float:left;background:#f00'><div style='width:70px;height:20px'></div></div>");
        assert_eq!(s.bounds(RED), Some((0, 0, 70, 20)));
        let s = shot("<div style='background:#0f0'><div style='float:left;width:50px;height:50px'></div></div><div style='height:10px;background:#00f'></div>");
        assert_eq!((s.bounds(LIME), s.bounds(BLUE).map(|b| b.1)), (None, Some(0)));
        for root in ["overflow:hidden", "overflow:auto", "float:left;width:100%", "position:absolute;width:100%", "display:inline-block;width:100%"] {
            let s = shot(&format!("<div style='background:#0f0;{root}'><div style='float:left;width:50px;height:50px'></div></div>"));
            assert_eq!(s.bounds(LIME), Some((0, 0, 400, 50)), "{root}");
        }
        // Such a root next to a float stands beside it, not under it.
        let s = shot("<div style='float:left;width:100px;height:50px;background:#f00'></div><div style='overflow:hidden;height:30px;background:#00f'></div>");
        assert_eq!(s.bounds(BLUE), Some((100, 0, 300, 30)));
        // A float is never above the line or block before it.
        let s = shot("<div style='height:40px'></div><div style='float:right;width:10px;height:10px;background:#f00'></div>");
        assert_eq!(s.bounds(RED), Some((390, 40, 10, 10)));
    }

    #[test]
    fn placed_boxes_stand_where_they_are_told() {
        // Moved from its place, a relative box leaves the others where they were.
        let s = shot("<div style='position:relative;left:30px;top:20px;width:50px;height:50px;background:#f00'></div><div style='width:50px;height:10px;background:#00f'></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((30, 20, 50, 50)), Some((0, 50, 30, 10))));
        // left wins over right, top over bottom.
        assert_eq!(place("<div style='position:relative;left:10px;right:50px;top:5px;bottom:50px;width:50px;height:50px;background:#f00'></div>", RED), (10, 5, 50, 50));
        assert_eq!(place("<div style='margin:50px;position:relative;right:10px;bottom:20px;width:50px;height:50px;background:#f00'></div>", RED), (40, 30, 50, 50));
        // An absolute box is placed in the padding box of the nearest placed ancestor, or else in the window.
        let inside = "<div style='margin:20px;border:10px solid #ccc;padding:15px;width:200px;height:100px;POS'><div style='position:absolute;ABS;background:#f00'></div></div>";
        let abs = |pos: &str, abs: &str| place(&inside.replace("POS", pos).replace("ABS", abs), RED);
        assert_eq!(abs("position:relative", "left:0;top:0;width:10px;height:10px"), (30, 30, 10, 10));
        assert_eq!(abs("", "left:0;top:0;width:10px;height:10px"), (0, 0, 10, 10));
        assert_eq!(abs("position:relative", "right:0;bottom:0;width:10px;height:10px"), (250, 150, 10, 10));
        assert_eq!(abs("", "right:0;bottom:0;width:10px;height:10px"), (390, 290, 10, 10));
        assert_eq!(abs("position:relative", "right:5px;bottom:5px;width:10px;height:10px"), (245, 145, 10, 10));
        // With both sides given and no size, it is stretched between them.
        assert_eq!(abs("position:relative", "inset:0"), (30, 30, 230, 130));
        assert_eq!(abs("position:relative", "left:10px;right:20px;top:30px;bottom:40px"), (40, 60, 200, 60));
        // Percentages are of that padding box.
        assert_eq!(abs("position:relative", "left:50%;top:50%;width:10%;height:10%"), (145, 95, 23, 13));
        // With both sides and a size, auto margins centre it.
        assert_eq!(abs("position:relative", "inset:0;margin:auto;width:30px;height:30px"), (130, 80, 30, 30));
        // A transform on an ancestor also makes it the one to be placed in.
        assert_eq!(abs("transform:translate(0)", "left:0;top:0;width:10px;height:10px"), (30, 30, 10, 10));
        // With no place given it stays where it would have been, and takes no room.
        let s = shot("<div style='height:40px'></div><div style='position:absolute;width:10px;height:10px;background:#f00'></div><div style='height:10px;width:50px;background:#00f'></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 40, 10, 10)), Some((10, 40, 40, 10))));
        // Without a width it is as wide as what it holds.
        assert_eq!(place("<div style='position:absolute;left:5px;top:5px;background:#f00'><div style='width:33px;height:22px'></div></div>", RED), (5, 5, 33, 22));
        // Fixed boxes are placed in the window.
        assert_eq!(place("<div style='position:relative;margin:50px'><div style='position:fixed;right:0;top:0;width:10px;height:10px;background:#f00'></div></div>", RED), (390, 0, 10, 10));
    }

    #[test]
    fn inline_boxes_fill_lines() {
        // Side by side when there is room, on the next line when not.
        let ib = |w: i32, c: &str| format!("<span style='display:inline-block;width:{w}px;height:20px;background:{c}'></span>");
        let s = shot(&format!("<div style='font-size:0'>{}{}{}</div>", ib(150, "#f00"), ib(150, "#00f"), ib(150, "#0f0")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((0, 0, 150, 20)), Some((150, 0, 150, 20)), Some((0, 20, 150, 20))));
        // Lines are aligned as text-align says.
        let line = |align: &str| shot(&format!("<div style='font-size:0;text-align:{align}'>{}</div>", ib(100, "#f00"))).bounds(RED).unwrap().0;
        assert_eq!((line("left"), line("center"), line("right"), line("start"), line("end")), (0, 150, 300, 0, 300));
        // White space between them is one space wide, however it is written; with none there is no gap.
        let gap = |between: &str| { let s = shot(&format!("<div style='font:20px sans-serif'>{}{between}{}</div>", ib(50, "#f00"), ib(50, "#00f"))); s.bounds(BLUE).unwrap().0 - 50 };
        assert_eq!(gap(""), 0);
        assert!(gap(" ") > 2 && gap(" ") < 12);
        assert_eq!((gap(" "), gap(" "), gap(" ")), (gap("\n\n   \t"), gap("  "), gap("<!-- x --> ")));
        // A line is as tall as line-height says; the next block starts below it.
        let s = shot("<div style='font:20px sans-serif;line-height:50px'>x</div><div style='height:10px;background:#00f'></div>");
        assert_eq!(s.bounds(BLUE).map(|b| b.1), Some(50));
        let s = shot("<div style='font:20px sans-serif;line-height:2'>x<br>x</div><div style='height:10px;background:#00f'></div>");
        assert_eq!(s.bounds(BLUE).map(|b| b.1), Some(80));
        // The first line is set in by text-indent.
        let s = shot(&format!("<div style='font-size:0;text-indent:40px;width:200px'>{}{}</div>", ib(150, "#f00"), ib(150, "#00f")));
        assert_eq!((s.bounds(RED).map(|b| b.0), s.bounds(BLUE).map(|b| (b.0, b.1))), (Some(40), Some((0, 20))));
        // Text wraps at spaces when it must, and not when told not to.
        let tall = |style: &str| shot(&format!("<div style='width:100px;font:20px/20px sans-serif;{style}'>aaaa bbbb cccc dddd eeee</div><div style='height:10px;background:#00f'></div>")).bounds(BLUE).unwrap().1;
        assert!(tall("") >= 40);
        assert_eq!((tall("white-space:nowrap"), tall("white-space:pre")), (20, 20));
        // Line ends in the source count when white space is kept.
        let lines = |ws: &str| shot(&format!("<div style='font:20px/20px sans-serif;white-space:{ws}'>a\nb\nc</div><div style='height:10px;background:#00f'></div>")).bounds(BLUE).unwrap().1;
        assert_eq!((lines("normal"), lines("nowrap"), lines("pre"), lines("pre-wrap"), lines("pre-line")), (20, 20, 60, 60, 60));
        // Inline boxes stand on the baseline by default, and may be raised to the top of the line or dropped to its foot.
        let two = |va: &str| { let s = shot(&format!("<div style='font-size:0'><span style='display:inline-block;width:10px;height:60px'></span><span style='display:inline-block;width:10px;height:20px;background:#f00;vertical-align:{va}'></span></div>")); s.bounds(RED).unwrap().1 };
        assert_eq!((two("baseline"), two("top"), two("bottom")), (40, 0, 40));
        // A padded inline box does not make its line taller, but its background is painted.
        let s = shot("<div style='font:20px/20px sans-serif'><span style='padding:10px;background:#f00'>x</span></div><div style='height:10px;background:#00f'></div>");
        assert_eq!(s.bounds(BLUE).map(|b| b.1), Some(20));
        assert!(s.bounds(RED).unwrap().3 >= 30);
    }

    #[test]
    fn flexible_boxes_share_the_main_axis() {
        let item = |c: &str, style: &str| format!("<div style='background:{c};{style}'></div>");
        let flex = |style: &str, items: &str| shot(&format!("<div style='display:flex;width:300px;height:100px;{style}'>{items}</div>"));
        let three = format!("{}{}{}", item("#f00", "width:50px"), item("#00f", "width:50px"), item("#0f0", "width:50px"));
        // In a row, from the start, stretched to the height of the line.
        let s = flex("", &three);
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((0, 0, 50, 100)), Some((50, 0, 50, 100)), Some((100, 0, 50, 100))));
        // The room left over, placed as justify-content says.
        let xs = |style: &str| { let s = flex(style, &three); (s.bounds(RED).unwrap().0, s.bounds(BLUE).unwrap().0, s.bounds(LIME).unwrap().0) };
        assert_eq!(xs("justify-content:flex-end"), (150, 200, 250));
        assert_eq!(xs("justify-content:center"), (75, 125, 175));
        assert_eq!(xs("justify-content:space-between"), (0, 125, 250));
        assert_eq!(xs("justify-content:space-around"), (25, 125, 225));
        assert_eq!(xs("justify-content:space-evenly"), (38, 125, 213));
        assert_eq!(xs("flex-direction:row-reverse"), (250, 200, 150));
        assert_eq!(xs("gap:10px"), (0, 60, 120));
        assert_eq!(xs("column-gap:20px;justify-content:flex-end"), (110, 180, 250));
        // Across the line, as align-items says.
        let ys = |style: &str| { let s = flex(style, &item("#f00", "width:50px;height:20px")); let b = s.bounds(RED).unwrap(); (b.1, b.3) };
        assert_eq!((ys(""), ys("align-items:flex-start"), ys("align-items:center"), ys("align-items:flex-end"), ys("align-items:stretch")), ((0, 20), (0, 20), (40, 20), (80, 20), (0, 20)));
        let s = flex("align-items:flex-end", &format!("{}{}", item("#f00", "width:50px;height:20px"), item("#00f", "width:50px;height:20px;align-self:flex-start")));
        assert_eq!((s.bounds(RED).unwrap().1, s.bounds(BLUE).unwrap().1), (80, 0));
        // Growing: the room left is shared by the growth factors.
        let ws = |a: &str, b: &str| { let s = flex("", &format!("{}{}", item("#f00", a), item("#00f", b))); (s.bounds(RED).unwrap().2, s.bounds(BLUE).unwrap().2) };
        assert_eq!(ws("flex-grow:1", "flex-grow:1"), (150, 150));
        assert_eq!(ws("flex-grow:1", "flex-grow:2"), (100, 200));
        assert_eq!(ws("width:60px;flex-grow:1", "width:40px;flex-grow:3"), (110, 190));
        assert_eq!(ws("flex:1", "flex:1;width:100px"), (150, 150));
        assert_eq!(ws("flex:1", "width:100px"), (200, 100));
        assert_eq!(ws("flex:0 0 70px", "flex:1 1 0"), (70, 230));
        assert_eq!(ws("flex:none;width:70px", "flex:auto"), (70, 230));
        // Factors that add up to less than one leave room unused.
        assert_eq!(ws("flex-grow:.25;width:0", "width:100px"), (50, 100));
        // A growing item stops at its max-width, and the others take what it leaves.
        assert_eq!(ws("flex-grow:1;max-width:50px", "flex-grow:1"), (50, 250));
        // Shrinking: what is too much is taken off in proportion to shrink factor times base size.
        assert_eq!(ws("width:200px", "width:200px"), (150, 150));
        assert_eq!(ws("width:300px", "width:100px"), (225, 75));
        assert_eq!(ws("width:200px;flex-shrink:0", "width:200px"), (200, 100));
        assert_eq!(ws("width:200px;flex-shrink:3", "width:200px;flex-shrink:1"), (125, 175));
        // An item does not shrink below its min-width.
        assert_eq!(ws("width:200px;min-width:180px", "width:200px"), (180, 120));
        // flex-basis is the size to start from, in place of width.
        assert_eq!(ws("flex-basis:100px;width:20px", "flex-basis:50px"), (100, 50));
        // An auto margin takes all the room left before justify-content sees it.
        let s = flex("justify-content:center", &format!("{}{}", item("#f00", "width:50px"), item("#00f", "width:50px;margin-left:auto")));
        assert_eq!((s.bounds(RED).unwrap().0, s.bounds(BLUE).unwrap().0), (0, 250));
        let s = flex("", &item("#f00", "width:50px;height:20px;margin:auto"));
        assert_eq!(s.bounds(RED), Some((125, 40, 50, 20)));
        // order moves items without changing the source.
        let s = flex("", &format!("{}{}{}", item("#f00", "width:50px;order:2"), item("#00f", "width:50px"), item("#0f0", "width:50px;order:-1")));
        assert_eq!((s.bounds(LIME).unwrap().0, s.bounds(BLUE).unwrap().0, s.bounds(RED).unwrap().0), (0, 50, 100));
    }

    #[test]
    fn flexible_boxes_wrap_and_stand_in_columns() {
        let item = |c: &str, style: &str| format!("<div style='background:{c};{style}'></div>");
        let flex = |style: &str, items: &str| shot(&format!("<div style='display:flex;width:300px;height:100px;{style}'>{items}</div>"));
        // A column: the main axis runs down, and items are stretched across.
        let s = flex("flex-direction:column", &format!("{}{}", item("#f00", "height:20px"), item("#00f", "flex:1")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 300, 20)), Some((0, 20, 300, 80))));
        let s = flex("flex-direction:column;align-items:center;justify-content:flex-end", &item("#f00", "width:50px;height:20px"));
        assert_eq!(s.bounds(RED), Some((125, 80, 50, 20)));
        let s = flex("flex-direction:column-reverse", &format!("{}{}", item("#f00", "height:20px"), item("#00f", "height:30px")));
        assert_eq!((s.bounds(RED).unwrap().1, s.bounds(BLUE).unwrap().1), (80, 50));
        // Without wrapping items shrink to fit; with it they go to a new line, and lines share the height.
        let wide = format!("{}{}{}", item("#f00", "width:120px"), item("#00f", "width:120px"), item("#0f0", "width:120px"));
        let s = flex("", &wide);
        assert_eq!((s.bounds(RED), s.bounds(LIME)), (Some((0, 0, 100, 100)), Some((200, 0, 100, 100))));
        let s = flex("flex-wrap:wrap;align-content:flex-start", &format!("{}{}{}", item("#f00", "width:120px;height:10px"), item("#00f", "width:120px;height:20px"), item("#0f0", "width:120px;height:10px")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((0, 0, 120, 10)), Some((120, 0, 120, 20)), Some((0, 20, 120, 10))));
        let s = flex("flex-flow:row wrap;gap:10px 20px;align-content:flex-start", &format!("{}{}{}", item("#f00", "width:140px;height:10px"), item("#00f", "width:140px;height:10px"), item("#0f0", "width:140px;height:10px")));
        assert_eq!((s.bounds(BLUE), s.bounds(LIME)), (Some((160, 0, 140, 10)), Some((0, 20, 140, 10))));
        // A flex container as wide as its container, or as its items when inline.
        let s = shot("<div style='display:flex;background:#0f0'><div style='width:50px;height:20px'></div></div>");
        assert_eq!(s.bounds(LIME), Some((0, 0, 400, 20)));
        let s = shot("<div style='display:inline-flex;background:#0f0'><div style='width:50px;height:20px'></div></div>");
        assert_eq!(s.bounds(LIME), Some((0, 0, 50, 20)));
        // Text straight inside is an item of its own; floats and clears mean nothing there; margins do not collapse.
        let s = shot("<div style='display:flex;width:300px'><div style='float:right;clear:both;width:50px;height:20px;background:#f00'></div><div style='width:50px;height:20px;margin-top:10px;background:#00f'></div></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 50, 20)), Some((50, 10, 50, 20))));
        let s = shot("<div style='display:flex;flex-direction:column'><div style='height:20px;margin-bottom:10px'></div><div style='height:20px;margin-top:10px;background:#00f'></div></div>");
        assert_eq!(s.bounds(BLUE).map(|b| b.1), Some(40));
        // A box that is only its contents gives its children to the container.
        let s = shot("<div style='display:flex;width:300px;height:50px'><div style='display:contents'><div style='flex:1;background:#f00'></div><div style='flex:1;background:#00f'></div></div></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 150, 50)), Some((150, 0, 150, 50))));
    }

    #[test]
    fn grids_place_items_in_tracks() {
        let cell = |c: &str, style: &str| format!("<div style='background:{c};{style}'></div>");
        let grid = |style: &str, items: &str| shot(&format!("<div style='display:grid;width:300px;{style}'>{items}</div>"));
        let rgb = format!("{}{}{}", cell("#f00", ""), cell("#00f", ""), cell("#0f0", ""));
        // Fixed, shared and mixed columns; items fill them in order, row by row, stretched.
        let s = grid("grid-template-columns:100px 200px;grid-template-rows:30px 40px", &rgb);
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((0, 0, 100, 30)), Some((100, 0, 200, 30)), Some((0, 30, 100, 40))));
        let s = grid("grid-template-columns:1fr 2fr;grid-auto-rows:20px", &rgb);
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((0, 0, 100, 20)), Some((100, 0, 200, 20)), Some((0, 20, 100, 20))));
        let s = grid("grid-template-columns:60px 1fr 1fr;grid-auto-rows:20px", &rgb);
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((0, 0, 60, 20)), Some((60, 0, 120, 20)), Some((180, 0, 120, 20))));
        let s = grid("grid-template-columns:repeat(3, 1fr);grid-auto-rows:20px;gap:10px 30px", &format!("{rgb}{}", cell("#ff0", "")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME), s.bounds(YELLOW)), (Some((0, 0, 80, 20)), Some((110, 0, 80, 20)), Some((220, 0, 80, 20)), Some((0, 30, 80, 20))));
        let s = grid("grid-template-columns:25% auto;grid-auto-rows:20px", &rgb);
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 75, 20)), Some((75, 0, 225, 20))));
        let s = grid("grid-template-columns:minmax(50px, 100px) 1fr;grid-auto-rows:20px", &rgb);
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 100, 20)), Some((100, 0, 200, 20))));
        // As many columns as fit.
        let s = grid("grid-template-columns:repeat(auto-fill, 90px);grid-auto-rows:20px", &format!("{rgb}{}", cell("#ff0", "")));
        assert_eq!((s.bounds(LIME), s.bounds(YELLOW)), (Some((180, 0, 90, 20)), Some((0, 20, 90, 20))));
        // Rows that are not sized are as tall as what is in them.
        let s = grid("grid-template-columns:1fr 1fr", &format!("{}{}{}", cell("#f00", "height:30px"), cell("#00f", ""), cell("#0f0", "height:10px")));
        assert_eq!((s.bounds(BLUE), s.bounds(LIME)), (Some((150, 0, 150, 30)), Some((0, 30, 150, 10))));
        // Items placed by line number, by span, from the end, and by area name.
        let at = |place: &str| grid("grid-template-columns:repeat(3, 100px);grid-template-rows:repeat(3, 20px)", &cell("#f00", place)).bounds(RED).unwrap();
        assert_eq!(at("grid-column:2;grid-row:2"), (100, 20, 100, 20));
        assert_eq!(at("grid-column:2 / 4;grid-row:1 / 3"), (100, 0, 200, 40));
        assert_eq!(at("grid-column:span 2;grid-row:3"), (0, 40, 200, 20));
        assert_eq!(at("grid-column:2 / span 2;grid-row:1 / span 3"), (100, 0, 200, 60));
        assert_eq!(at("grid-column:1 / -1;grid-row:-2"), (0, 40, 300, 20));
        assert_eq!(at("grid-column-start:3;grid-row-end:3"), (200, 20, 100, 20));
        assert_eq!(at("grid-area:2 / 1 / 4 / 3"), (0, 20, 200, 40));
        let s = grid("grid-template:\"head head\" 20px \"side main\" 40px / 100px 200px", &format!("{}{}{}", cell("#f00", "grid-area:main"), cell("#00f", "grid-area:head"), cell("#0f0", "grid-area:side")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((100, 20, 200, 40)), Some((0, 0, 300, 20)), Some((0, 20, 100, 40))));
        let s = grid("grid-template-columns:[a] 100px [b] 100px [c] 100px [d];grid-auto-rows:20px", &cell("#f00", "grid-column:b / d"));
        assert_eq!(s.bounds(RED), Some((100, 0, 200, 20)));
        // Items placed by hand do not move those that are not: the others fill the cells left.
        let s = grid("grid-template-columns:repeat(2, 150px);grid-auto-rows:20px", &format!("{}{}{}", cell("#f00", "grid-column:1;grid-row:1"), cell("#00f", ""), cell("#0f0", "")));
        assert_eq!((s.bounds(BLUE), s.bounds(LIME)), (Some((150, 0, 150, 20)), Some((0, 20, 150, 20))));
        // Filling by columns.
        let s = grid("grid-auto-flow:column;grid-template-rows:20px 20px;grid-auto-columns:50px", &rgb);
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((0, 0, 50, 20)), Some((0, 20, 50, 20)), Some((50, 0, 50, 20))));
        // Dense filling goes back to holes.
        let holes = |flow: &str| grid(&format!("grid-template-columns:repeat(3, 100px);grid-auto-rows:20px;grid-auto-flow:{flow}"), &format!("{}{}{}", cell("#f00", "grid-column:span 2"), cell("#00f", "grid-column:span 2"), cell("#0f0", ""))).bounds(LIME).unwrap();
        assert_eq!((holes("row"), holes("row dense")), ((200, 20, 100, 20), (200, 0, 100, 20)));
        // Items aligned inside their cells; tracks aligned inside the grid.
        let inside = |style: &str, own: &str| grid(&format!("grid-template-columns:100px;grid-template-rows:60px;{style}"), &cell("#f00", &format!("width:20px;height:10px;{own}"))).bounds(RED).unwrap();
        assert_eq!(inside("", ""), (0, 0, 20, 10));
        assert_eq!(inside("justify-items:center;align-items:end", ""), (40, 50, 20, 10));
        assert_eq!(inside("place-items:center", ""), (40, 25, 20, 10));
        assert_eq!(inside("place-items:center", "justify-self:end;align-self:start"), (80, 0, 20, 10));
        assert_eq!(inside("justify-content:center", ""), (100, 0, 20, 10));
        assert_eq!(inside("justify-content:end;height:100px;align-content:end", ""), (200, 40, 20, 10));
        // An inline grid is as wide as its tracks.
        let s = shot("<div style='display:inline-grid;grid-template-columns:50px 70px;background:#0f0'><div style='height:10px'></div></div>");
        assert_eq!(s.bounds(LIME).map(|b| (b.0, b.2, b.3)), Some((0, 120, 10)));
    }

    #[test]
    fn tables_line_up_rows_and_columns() {
        let td = |c: &str, style: &str, attrs: &str| format!("<td {attrs} style='padding:0;background:{c};{style}'></td>");
        let table = |style: &str, rows: &str| shot(&format!("<table style='border-spacing:0;{style}'>{rows}</table>"));
        // Cells of a row are as tall as the tallest; cells of a column as wide as the widest.
        let s = table("", &format!("<tr>{}{}</tr><tr>{}{}</tr>", td("#f00", "width:50px;height:20px", ""), td("#00f", "width:30px;height:40px", ""), td("#0f0", "width:80px;height:10px", ""), td("#ff0", "", "")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME), s.bounds(YELLOW)), (Some((0, 0, 80, 40)), Some((80, 0, 30, 40)), Some((0, 40, 80, 10)), Some((80, 40, 30, 10))));
        // A cell across columns or rows.
        let s = table("", &format!("<tr>{}{}{}</tr><tr>{}{}</tr>", td("#f00", "width:50px;height:20px", ""), td("#00f", "width:50px", ""), td("#0f0", "width:50px", "rowspan=2"), td("#ff0", "height:20px", "colspan=2"), ""));
        assert_eq!((s.bounds(LIME), s.bounds(YELLOW)), (Some((100, 0, 50, 40)), Some((0, 20, 100, 20))));
        // Spacing goes between cells and round the edge; two pixels unless said.
        let s = shot(&format!("<table><tr>{}{}</tr></table>", td("#f00", "width:50px;height:20px", ""), td("#00f", "width:50px", "")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((2, 2, 50, 20)), Some((54, 2, 50, 20))));
        let s = table("border-spacing:10px 5px", &format!("<tr>{}{}</tr>", td("#f00", "width:50px;height:20px", ""), td("#00f", "width:50px", "")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((10, 5, 50, 20)), Some((70, 5, 50, 20))));
        // A table is as wide as its cells need, or as wide as told, the extra shared out.
        let s = table("width:300px", &format!("<tr>{}{}</tr>", td("#f00", "height:20px", ""), td("#00f", "", "")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 150, 20)), Some((150, 0, 150, 20))));
        let s = table("width:300px", &format!("<tr>{}{}</tr>", td("#f00", "height:20px;width:100px", ""), td("#00f", "", "")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 100, 20)), Some((100, 0, 200, 20))));
        let s = table("width:300px", &format!("<tr>{}{}</tr>", td("#f00", "height:20px;width:25%", ""), td("#00f", "", "")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 75, 20)), Some((75, 0, 225, 20))));
        // With a fixed layout the first row decides, and the rest share evenly.
        let s = table("width:300px;table-layout:fixed", &format!("<tr>{}{}{}</tr>", td("#f00", "height:20px;width:60px", ""), td("#00f", "", ""), td("#0f0", "", "")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((0, 0, 60, 20)), Some((60, 0, 120, 20)), Some((180, 0, 120, 20))));
        // What is in a cell stands in the middle of it unless told otherwise.
        let inner = |va: &str| table("", &format!("<tr><td style='padding:0;{va}'><div style='width:10px;height:20px;background:#f00'></div></td><td style='padding:0'><div style='height:100px'></div></td></tr>")).bounds(RED).unwrap().1;
        assert_eq!((inner(""), inner("vertical-align:top"), inner("vertical-align:bottom"), inner("vertical-align:middle")), (40, 0, 80, 40));
        // Cells have a pixel of padding unless the page says otherwise.
        let s = shot("<table style='border-spacing:0'><tr><td style='background:#f00'><div style='width:10px;height:10px'></div></td></tr></table>");
        assert_eq!(s.bounds(RED), Some((0, 0, 12, 12)));
        // The caption stands above, or below when asked; head and foot go first and last wherever they are written.
        let s = shot(&format!("<table style='border-spacing:0'><caption style='height:10px;background:#00f'></caption><tr>{}</tr></table>", td("#f00", "width:50px;height:20px", "")));
        assert_eq!((s.bounds(BLUE), s.bounds(RED)), (Some((0, 0, 50, 10)), Some((0, 10, 50, 20))));
        let s = shot(&format!("<table style='border-spacing:0'><caption style='height:10px;background:#00f;caption-side:bottom'></caption><tr>{}</tr></table>", td("#f00", "width:50px;height:20px", "")));
        assert_eq!((s.bounds(BLUE), s.bounds(RED)), (Some((0, 20, 50, 10)), Some((0, 0, 50, 20))));
        let s = table("", &format!("<tfoot><tr>{}</tr></tfoot><tbody><tr>{}</tr></tbody><thead><tr>{}</tr></thead>", td("#f00", "width:50px;height:10px", ""), td("#00f", "height:20px", ""), td("#0f0", "height:30px", "")));
        assert_eq!((s.bounds(LIME).map(|b| b.1), s.bounds(BLUE).map(|b| b.1), s.bounds(RED).map(|b| b.1)), (Some(0), Some(30), Some(50)));
        // Boxes made to act as tables get the rows and tables they lack.
        let s = shot("<div style='display:table;border-spacing:0'><div style='display:table-cell;width:50px;height:20px;background:#f00'></div><div style='display:table-cell;width:30px;background:#00f'></div></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 50, 20)), Some((50, 0, 30, 20))));
        let s = shot("<div><span style='display:table-cell;width:50px;height:20px;background:#f00'></span><span style='display:table-cell;width:30px;background:#00f'></span></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 50, 20)), Some((50, 0, 30, 20))));
    }

    #[test]
    fn columns_split_what_is_in_them() {
        let blocks = "<div style='height:40px;background:#f00'></div><div style='height:40px;background:#00f'></div><div style='height:40px;background:#0f0'></div><div style='height:40px;background:#ff0'></div>";
        let s = shot(&format!("<div style='column-count:2;column-gap:0'>{blocks}</div><div style='height:5px;background:#0ff'></div>"));
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME), s.bounds(YELLOW), s.bounds(CYAN)), (Some((0, 0, 200, 40)), Some((0, 40, 200, 40)), Some((200, 0, 200, 40)), Some((200, 40, 200, 40)), Some((0, 80, 400, 5))));
        let s = shot(&format!("<div style='column-count:2;column-gap:40px'>{blocks}</div>"));
        assert_eq!((s.bounds(RED), s.bounds(LIME)), (Some((0, 0, 180, 40)), Some((220, 0, 180, 40))));
        // By width: as many columns of at least that width as fit.
        let s = shot(&format!("<div style='column-width:90px;column-gap:0'>{blocks}</div>"));
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(YELLOW)), (Some((0, 0, 100, 40)), Some((100, 0, 100, 40)), Some((300, 0, 100, 40))));
        // A rule is drawn in the middle of the gap.
        let s = shot(&format!("<div style='column-count:2;column-gap:40px;column-rule:4px solid #0ff'>{blocks}</div>"));
        assert_eq!(s.bounds(CYAN), Some((198, 0, 4, 80)));
        // What spans all the columns breaks them in two sets.
        let s = shot("<div style='column-count:2;column-gap:0'><div style='height:20px;background:#f00'></div><div style='height:20px;background:#00f'></div><div style='column-span:all;height:10px;background:#0ff'></div><div style='height:20px;background:#0f0'></div><div style='height:20px;background:#ff0'></div></div>");
        assert_eq!((s.bounds(BLUE), s.bounds(CYAN), s.bounds(LIME), s.bounds(YELLOW)), (Some((200, 0, 200, 20)), Some((0, 20, 400, 10)), Some((0, 30, 200, 20)), Some((200, 30, 200, 20))));
    }

    #[test]
    fn lengths_are_worked_out_from_their_units() {
        let w = |style: &str| place(&format!("<div style='font-size:20px;width:200px'><div style='height:10px;background:#f00;{style}'></div></div>"), RED).2;
        assert_eq!((w("width:5em"), w("width:5rem"), w("width:50%"), w("width:25vw"), w("width:10vh"), w("width:1in"), w("width:72pt"), w("width:6pc"), w("width:2.54cm"), w("width:25.4mm"), w("width:10vmin"), w("width:10vmax")), (100, 80, 100, 100, 30, 96, 96, 96, 96, 96, 30, 40));
        // The font size of the element itself is what its em means, and a percentage font size is of the parent's.
        assert_eq!((w("font-size:10px;width:5em"), w("font-size:50%;width:5em"), w("font-size:2em;width:2em"), w("font-size:1.5rem;width:2em")), (50, 50, 80, 48));
        // Sums and limits.
        assert_eq!((w("width:calc(100% - 50px)"), w("width:calc(50% + 2em)"), w("width:calc(100% / 4)"), w("width:calc(10px * 3 + 1em)"), w("width:calc((100% - 20px) / 2)")), (150, 140, 50, 50, 90));
        assert_eq!((w("width:min(90px, 80px)"), w("width:max(90px, 80px)"), w("width:clamp(50px, 1em, 150px)"), w("width:clamp(50px, 10em, 150px)"), w("width:clamp(50px, 70px, 150px)"), w("width:min(10px, 20px, 5px)")), (80, 90, 50, 150, 70, 5));
        // Custom properties, with what to use when one is missing.
        assert_eq!((w("--w:70px;width:var(--w)"), w("width:var(--none, 30px)"), w("--a:20px;--b:calc(var(--a) * 2);width:var(--b)")), (70, 30, 40));
        let s = shot("<style>:root { --w: 120px } div { width: var(--w); height: 10px; background: #f00 } .n { --w: 60px; background: #00f }</style><div></div><div class=n></div>");
        assert_eq!((s.bounds(RED).map(|b| b.2), s.bounds(BLUE).map(|b| b.2)), (Some(120), Some(60)));
        // A declaration that makes no sense is passed over, and the one before it stands.
        assert_eq!((w("width:30px;width:nonsense"), w("width:30px;width:-5px"), w("width:30px;width:10"), w("width:30px;width:calc(1px +)"), w("width:30px;width:10 px")), (30, 30, 30, 30, 30));
        // Zero needs no unit.
        assert_eq!(place("<div style='width:50px;height:10px;margin-left:0;padding:0 0 0 20px;background:#f00'></div>", RED), (0, 0, 70, 10));
    }

    #[test]
    #[ignore = "a first child's top margin in percent is taken of the wrong width when it joins its parent's: see the report"]
    fn a_margin_in_percent_is_of_the_container_it_is_in() {
        // CSS 2.2, 8.3: percentages of margin-top are of the width of the box's containing block, here 200 pixels.
        assert_eq!(place("<div style='width:200px'><div style='margin-top:10%;height:10px;background:#f00'></div></div>", RED), (0, 20, 200, 10));
    }

    #[test]
    fn flow_roots_hold_their_floats_and_margins() {
        // CSS Display 3, 2.1: flow-root makes a block that is a root for floats and keeps its children's margins in.
        let s = shot("<div style='background:#0f0;display:flow-root'><div style='float:left;width:50px;height:50px'></div></div>");
        assert_eq!(s.bounds(LIME), Some((0, 0, 400, 50)));
        let s = shot("<div style='background:#0f0;display:flow-root'><div style='margin-top:40px;height:20px;background:#f00'></div></div>");
        assert_eq!(s.bounds(LIME).map(|b| b.1), Some(0));
    }

    #[test]
    fn cells_with_a_height_centre_what_is_in_them() {
        // CSS 2.2, 17.5.3: the content of a cell is placed in it by vertical-align, whose value for cells is middle unless set.
        let inner = |va: &str| shot(&format!("<table style='border-spacing:0'><tr><td style='padding:0;height:100px;{va}'><div style='width:10px;height:20px;background:#f00'></div></td></tr></table>")).bounds(RED).unwrap().1;
        assert_eq!((inner(""), inner("vertical-align:top"), inner("vertical-align:bottom"), inner("vertical-align:middle")), (40, 0, 80, 40));
    }

    #[test]
    fn wrapped_flex_lines_share_the_height() {
        // Flexbox 1, 8.4 and 9.4: by default the lines are stretched to take up the container's height, and items to fill their lines.
        let item = |c: &str| format!("<div style='background:{c};width:120px'></div>");
        let s = shot(&format!("<div style='display:flex;flex-wrap:wrap;width:300px;height:100px'>{}{}{}</div>", item("#f00"), item("#00f"), item("#0f0")));
        assert_eq!((s.bounds(RED), s.bounds(BLUE), s.bounds(LIME)), (Some((0, 0, 120, 50)), Some((120, 0, 120, 50)), Some((0, 50, 120, 50))));
    }

    #[test]
    #[ignore = "min(), max() and clamp() do not weigh percentages against lengths: see the report"]
    fn limits_weigh_percentages_against_lengths() {
        // CSS Values 4, 10.2: the arguments are compared once the percentages are known; here the container is 200 wide.
        let w = |style: &str| place(&format!("<div style='width:200px'><div style='height:10px;background:#f00;{style}'></div></div>"), RED).2;
        assert_eq!((w("width:min(50%, 80px)"), w("width:max(50%, 80px)"), w("width:clamp(50px, 10%, 150px)"), w("width:clamp(50px, 90%, 150px)")), (80, 100, 50, 150));
        // And once the font size is known: here 20 pixels.
        assert_eq!(w("font-size:20px;width:max(5em, 80px)"), 100);
    }

    #[test]
    fn flex_lines_may_be_stacked_from_the_far_side() {
        // Flexbox 1, 5.2: with wrap-reverse the cross-start and cross-end sides are swapped, so the first line is at the bottom.
        let item = |c: &str| format!("<div style='background:{c};width:120px;height:10px'></div>");
        let s = shot(&format!("<div style='display:flex;flex-wrap:wrap-reverse;align-content:flex-start;width:300px;height:100px'>{}{}{}</div>", item("#f00"), item("#00f"), item("#0f0")));
        assert_eq!((s.bounds(RED).map(|b| b.1 + b.3), s.bounds(LIME).map(|b| b.1 + b.3)), (Some(100), Some(90)));
    }

    #[test]
    fn a_column_of_flex_items_is_packed_as_asked() {
        // Flexbox 1, 8.2: two items 20 tall in a column 100 tall leave 60 to be given out. Where each begins:
        let tops = |style: &str, first: &str, second: &str| {
            let s = shot(&format!("<div style='display:flex;flex-direction:column;height:100px;{style}'><div style='height:20px;background:#f00;{first}'></div><div style='height:20px;background:#00f;{second}'></div></div>"));
            (s.bounds(RED).unwrap().1, s.bounds(BLUE).unwrap().1)
        };
        assert_eq!(tops("", "", ""), (0, 20));
        assert_eq!(tops("justify-content:flex-end", "", ""), (60, 80));
        assert_eq!(tops("justify-content:center", "", ""), (30, 50));
        assert_eq!(tops("justify-content:space-between", "", ""), (0, 80));
        assert_eq!(tops("justify-content:space-around", "", ""), (15, 65));
        assert_eq!(tops("justify-content:space-evenly", "", ""), (20, 60));
        // Turned over, the column begins at the bottom, and its end is the top.
        assert_eq!(tops("flex-direction:column-reverse", "", ""), (80, 60));
        assert_eq!(tops("flex-direction:column-reverse;justify-content:flex-end", "", ""), (20, 0));
        assert_eq!(tops("flex-direction:column-reverse;justify-content:center", "", ""), (50, 30));
        // 8.1: a margin that is auto takes the room there is, before any of it is given out otherwise.
        assert_eq!(tops("justify-content:center", "", "margin-top:auto"), (0, 80));
        assert_eq!(tops("", "margin-bottom:auto", ""), (0, 80));
        assert_eq!(tops("", "margin-top:auto", ""), (60, 80));
        // 9.7: items too tall for the column are made shorter, each by its share.
        let s = shot("<div style='display:flex;flex-direction:column;height:100px'><div style='height:80px;overflow:hidden;background:#f00'></div><div style='height:120px;overflow:hidden;background:#00f'></div></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 400, 40)), Some((0, 40, 400, 60))));
        let s = shot("<div style='display:flex;flex-direction:column;height:100px'><div style='height:80px;overflow:hidden;flex-shrink:0;background:#f00'></div><div style='height:120px;overflow:hidden;background:#00f'></div></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 400, 80)), Some((0, 80, 400, 20))));
    }

    #[test]
    fn letters_are_shown_in_the_case_asked_for() {
        // CSS Text 3, 2.1: the text is painted as though it had been written in that case.
        let shown = |style: &str, text: &str| shot(&format!("<div style='font:30px sans-serif;{style}'>{text}</div>")).0.px;
        assert!(shown("text-transform:capitalize", "hello wORLD, it's 2day") == shown("", "Hello WORLD, It's 2day"));
        assert!(shown("text-transform:uppercase", "Hello world") == shown("", "HELLO WORLD"));
        assert!(shown("text-transform:lowercase", "Hello WORLD") == shown("", "hello world"));
        assert!(shown("text-transform:uppercase", "Hello world") != shown("", "Hello world"));
        // What is asked of a box is asked of what is in it, unless that says otherwise.
        assert!(shown("text-transform:uppercase", "ab <span style='text-transform:none'>cd</span>") == shown("", "AB <span>cd</span>"));
    }

    #[test]
    fn boxes_in_a_line_are_raised_and_lowered() {
        // CSS 2.2, 10.8.1. Two small boxes on a line: the first on the baseline, the second moved. (top, bottom) of each.
        let pair = |va: &str| {
            let s = shot(&format!("<div style='font:20px sans-serif;line-height:40px;margin-top:50px'><span style='display:inline-block;width:10px;height:10px;background:#f00'></span><span style='display:inline-block;width:10px;height:10px;background:#00f;vertical-align:{va}'></span></div>"));
            let (r, b) = (s.bounds(RED).unwrap(), s.bounds(BLUE).unwrap());
            (r.1 as i32, b.1 as i32)
        };
        let (red, blue) = pair("baseline");
        assert_eq!(red, blue);
        // A length raises the box by that much, or lowers it if less than nothing.
        let (red, blue) = pair("5px");
        assert_eq!(blue, red - 5);
        let (red, blue) = pair("-7px");
        assert_eq!(blue, red + 7);
        // A percentage is of the box's own line height: here a quarter of 40.
        let (red, blue) = pair("25%");
        assert_eq!(blue, red - 10);
        let (red, blue) = pair("super");
        assert!(blue < red && blue >= red - 12, "{blue} {red}");
        let (red, blue) = pair("sub");
        assert!(blue > red && blue <= red + 8, "{blue} {red}");
        // The top of the box at the top of the letters; its bottom at their bottom, which is below the baseline.
        let (red, top) = pair("text-top");
        let (_, bottom) = pair("text-bottom");
        assert!(top < red && bottom > red, "{top} {red} {bottom}");
        let letters = bottom + 10 - top;
        assert!((18..=32).contains(&letters), "letters of 20 pixels are {letters} tall");
    }

    #[test]
    fn what_does_not_fit_beside_a_float_goes_below_it() {
        // CSS 2.2, 9.5: a line box is moved down until there is room for what it must hold.
        let beside = |inner: &str| place(&format!("<div style='width:100px;font-size:0'><div style='float:left;width:80px;height:30px;background:#f00'></div>{inner}</div>"), BLUE);
        assert_eq!(beside("<span style='display:inline-block;width:20px;height:10px;background:#00f'></span>"), (80, 0, 20, 10));
        assert_eq!(beside("<span style='display:inline-block;width:50px;height:10px;background:#00f'></span>"), (0, 30, 50, 10));
        // And so is a box that keeps floats out of itself, if it is too wide to stand beside them.
        assert_eq!(beside("<div style='overflow:hidden;width:20px;height:10px;background:#00f'></div>"), (80, 0, 20, 10));
        assert_eq!(beside("<div style='overflow:hidden;width:50px;height:10px;background:#00f'></div>"), (0, 30, 50, 10));
        // Between two floats, one of them shorter: below the shorter is room enough.
        let s = place("<div style='width:100px;font-size:0'><div style='float:left;width:40px;height:30px;background:#f00'></div><div style='float:right;width:40px;height:10px;background:#0f0'></div><div style='overflow:hidden;width:50px;height:10px;background:#00f'></div></div>", BLUE);
        assert_eq!(s, (40, 10, 50, 10));
    }

    #[test]
    fn a_sticky_box_stays_in_view_while_its_container_does() {
        // CSS Positioned Layout 3, 3.4: it is held 10 pixels below the top of the window, but never leaves the box it is in.
        let page = "<div style='height:50px'></div><div style='height:400px'><div style='position:sticky;top:10px;height:20px;background:#f00'></div><div style='height:20px;background:#00f'></div></div><div style='height:1000px'></div>";
        assert_eq!(scrolled(page, 0.0).bounds(RED), Some((0, 50, 400, 20)));
        assert_eq!(scrolled(page, 30.0).bounds(RED), Some((0, 20, 400, 20)));
        let s = scrolled(page, 100.0);
        assert_eq!(s.bounds(RED), Some((0, 10, 400, 20)));
        // What comes after it stays where it was, and so has gone off the top.
        assert_eq!(s.bounds(BLUE), None);
        assert_eq!(scrolled(page, 300.0).bounds(RED), Some((0, 10, 400, 20)));
        // The container ends at 450: the box goes up with it.
        assert_eq!(scrolled(page, 430.0).bounds(RED), Some((0, 0, 400, 20)));
        assert_eq!(scrolled(page, 440.0).bounds(RED), Some((0, 0, 400, 10)));
        assert_eq!(scrolled(page, 460.0).bounds(RED), None);
    }

    #[test]
    fn the_first_letter_is_styled_by_itself() {
        // CSS Pseudo-Elements 4, 4.2. How wide the red behind the first letter is, if there is any.
        let red = |inner: &str| shot(&format!("<style>.f::first-letter {{ background: #f00 }}</style><div class=f style='font:40px sans-serif'>{inner}</div>")).bounds(RED).map(|b| b.2);
        let one = red("HHHH").expect("a first letter");
        assert!((15..40).contains(&one), "{one}");
        // Punctuation before the letter, and after it, belongs to it.
        let quoted = red("\u{201C}HHHH").unwrap();
        assert!(quoted > one + 5, "{quoted} {one}");
        assert!(red("\u{201C}H\u{201D}HHH").unwrap() > quoted + 5);
        // It is the first letter of the first line, though that is in a block inside.
        assert_eq!(red("<p style='margin:0'>HHHH</p>"), Some(one));
        assert_eq!(red("<span>HHHH</span>"), Some(one));
        // White space before it is not it.
        assert_eq!(red("  \n HHHH"), Some(one));
        // There is none where the line begins with something that is not text.
        assert_eq!(red("<span style='display:inline-block;width:10px;height:10px'></span>HHHH"), None);
        assert_eq!(red(""), None);
    }

    #[test]
    fn a_drawing_keeps_its_shape_when_one_side_is_given() {
        // CSS 2.2, 10.3.2 and 10.6.2: a replaced box with a ratio and one side given takes the other from the ratio.
        let svg = |style: &str| place(&format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 10' width='20' height='10' style='{style}'><rect width='20' height='10' fill='red'/></svg>"), RED);
        assert_eq!(svg(""), (0, 0, 20, 10));
        assert_eq!(svg("width:100px;height:auto"), (0, 0, 100, 50));
        assert_eq!(svg("height:50px;width:auto"), (0, 0, 100, 50));
        assert_eq!(svg("width:60px;height:30px"), (0, 0, 60, 30));
    }

    #[test]
    fn a_box_broken_into_columns_takes_what_is_in_it_along() {
        // CSS Multi-column 1, 3: the content is balanced over the columns, whatever boxes it is wrapped in.
        let s = shot("<div style='column-count:2;column-gap:0;width:200px'><section><div style='height:50px;background:#f00'></div><div style='height:50px;background:#00f'></div></section></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 100, 50)), Some((100, 0, 100, 50))));
    }

    #[test]
    fn rules_for_a_medium_hold_when_the_window_is_such() {
        // Media Queries 4. The window is 400 by 300, and a pixel of it is a pixel of the screen.
        let holds = |q: &str| shot(&format!("<style>@media {q} {{ .t {{ background: #f00 }} }}</style><div class=t style='height:10px'></div>")).bounds(RED).is_some();
        let mut wrong = Vec::new();
        let yes = ["(min-width: 400px)", "(max-width: 25em)", "(width: 400px)", "(min-height: 300px)", "(height: 300px)", "(min-width: 4in)", "(min-width: 10cm)", "(min-width: 100mm)", "(min-width: 300pt)",
            "(min-width: 25pc)", "(min-width: 0)", "(orientation: landscape)", "(aspect-ratio: 4/3)", "(aspect-ratio: 4 / 3)", "(min-aspect-ratio: 1/1)", "(max-aspect-ratio: 16/9)", "(min-resolution: 1dppx)",
            "(min-resolution: 96dpi)", "(resolution: 1x)", "(min-resolution: 30dpcm)", "(color)", "(min-color: 8)", "(prefers-color-scheme: light)",
            "(prefers-reduced-motion: no-preference)", "(hover: hover)", "(hover)", "(pointer: fine)", "(any-pointer: fine)", "(grid: 0)", "screen", "all", "not print", "only screen", "all and (min-width: 100px)",
            "screen and (min-width: 100px) and (max-width: 500px)", "print, (min-width: 100px)", "SCREEN AND (MIN-WIDTH: 100PX)", "(width >= 400px)", "(width <= 400px)", "(300px <= width < 500px)", "(height > 299px)",
            "(400px = width)", "(min-device-width: 100px)", "not screen and (max-width: 100px)"];
        let no = ["(min-width: 401px)", "(max-width: 24em)", "(width: 399px)", "(max-height: 299px)", "(min-width: 5in)", "(min-width: 11cm)", "(min-width: 301pt)", "(min-width: 26pc)", "(orientation: portrait)",
            "(aspect-ratio: 1/1)", "(max-aspect-ratio: 1/1)", "(max-resolution: 0.5dppx)", "(min-resolution: 2x)", "(monochrome)", "(min-color: 9)", "(prefers-color-scheme: dark)", "(prefers-reduced-motion: reduce)",
            "(hover: none)", "(pointer: coarse)", "(pointer: none)", "(grid)", "print", "not screen", "not all", "screen and (min-width: 100px) and (max-width: 200px)", "print and (min-width: 100px)",
            "(width > 400px)", "(width < 400px)", "(500px <= width)", "(min-width: 100)", "(min-width: 10furlongs)", "(flying: yes)", "screen and (flying: yes)", "tv"];
        for q in yes {
            if !holds(q) {
                wrong.push(format!("{q} should hold"));
            }
        }
        for q in no {
            if holds(q) {
                wrong.push(format!("{q} should not hold"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn rules_for_a_container_hold_when_the_container_is_such() {
        // CSS Containment 3, 3 and 4: a box 300 wide and 100 tall asks to be a container, and a rule asks about it.
        let holds = |container: &str, query: &str| shot(&format!("<style>@container {query} {{ .t {{ background: #f00 }} }}</style><div style='width:300px;height:100px;{container}'><div class=t style='height:10px'></div></div>")).bounds(RED).is_some();
        assert!(holds("container-type:inline-size", "(min-width: 250px)"));
        assert!(!holds("container-type:inline-size", "(min-width: 350px)"));
        assert!(holds("container-type:inline-size", "(max-width: 300px)"));
        assert!(holds("container-type:inline-size", "(width > 299px) and (width < 301px)"));
        assert!(!holds("container-type:inline-size", "not (min-width: 250px)"));
        // A box that is no container is not asked, and with none to ask the rule does not hold.
        assert!(!holds("", "(min-width: 250px)"));
        assert!(!holds("container-type:normal", "(min-width: 250px)"));
        // By name: only the container so named answers.
        assert!(holds("container-type:inline-size;container-name:side", "side (min-width: 250px)"));
        assert!(!holds("container-type:inline-size;container-name:side", "main (min-width: 250px)"));
        assert!(holds("container:side / inline-size", "side (min-width: 250px)"));
        assert!(holds("container:main side / inline-size", "side (min-width: 250px)"));
        assert!(!holds("container:side / inline-size", "side (min-width: 350px)"));
        assert!(holds("container:side / inline-size", "(min-width: 250px)"));
        // Its height may be asked of a container of both sizes.
        assert!(holds("container-type:size", "(min-height: 80px)"));
        assert!(!holds("container-type:size", "(min-height: 120px)"));
        assert!(holds("container:box / size", "box (height: 100px) and (width: 300px)"));
        // The nearest container is the one asked, though one further out would say otherwise.
        let nested = |inner: u32, outer: u32| shot(&format!("<style>@container (min-width: 250px) {{ .t {{ background: #f00 }} }}</style><div style='width:{outer}px;container-type:inline-size'><div style='width:{inner}px;container-type:inline-size'><div class=t style='height:10px'></div></div></div>")).bounds(RED).is_some();
        assert!((nested(300, 200), nested(200, 300)) == (true, false));
        // Inside a rule for a medium, both must hold.
        let both = |media: &str| shot(&format!("<style>@media {media} {{ @container (min-width: 250px) {{ .t {{ background: #f00 }} }} }}</style><div style='width:300px;container-type:inline-size'><div class=t style='height:10px'></div></div>")).bounds(RED).is_some();
        assert!((both("screen"), both("print")) == (true, false));
    }

    #[test]
    fn a_property_of_the_pages_own_may_be_given_a_first_value() {
        // CSS Properties and Values API 1, 2: @property.
        let wide = |rule: &str, outer: &str, inner: &str| place(&format!("<style>{rule}</style><div style='width:300px;{outer}'><div style='height:10px;background:#f00;{inner}'></div></div>"), RED).2;
        let known = "@property --w { syntax: '<length>'; inherits: false; initial-value: 40px }";
        assert_eq!(wide(known, "", "width:var(--w)"), 40);
        // One that is not inherited is not got from the box outside; one that is, is.
        assert_eq!(wide(known, "--w:80px", "width:var(--w)"), 40);
        assert_eq!(wide("@property --w { syntax: '<length>'; inherits: true; initial-value: 40px }", "--w:80px", "width:var(--w)"), 80);
        assert_eq!(wide(known, "", "--w:60px;width:var(--w)"), 60);
        assert_eq!(wide(known, "", "width:var(--w, 90px)"), 40);
        // A property nobody spoke of has no value, and what is said in case of that is used.
        assert_eq!(wide("", "", "width:var(--w, 90px)"), 90);
        assert_eq!(wide("", "--w:80px", "width:var(--w)"), 80);
    }

    #[test]
    fn a_box_is_cut_to_the_shape_it_gives() {
        // CSS Masking 1, 5.1 (inset()) and CSS 2.2, 11.1.2 (clip): what is left of a red box 100 square.
        let left = |style: &str| shot(&format!("<div class=a style='left:0;top:0;width:100px;height:100px;background:#f00;{style}'></div>")).bounds(RED);
        assert_eq!(left("clip-path:inset(10px)"), Some((10, 10, 80, 80)));
        assert_eq!(left("clip-path:inset(10px 20px)"), Some((20, 10, 60, 80)));
        assert_eq!(left("clip-path:inset(10px 20px 30px)"), Some((20, 10, 60, 60)));
        assert_eq!(left("clip-path:inset(10px 20px 30px 40px)"), Some((40, 10, 40, 60)));
        assert_eq!(left("clip-path:inset(10% 25%)"), Some((25, 10, 50, 80)));
        assert_eq!(left("clip-path:inset(10px round 5px)"), Some((10, 10, 80, 80)));
        assert_eq!(left("clip-path:inset(60px)"), None);
        assert_eq!(left("clip-path:none"), Some((0, 0, 100, 100)));
        // The old way: the edges of a rectangle, each measured from the top or the left of the box.
        assert_eq!(left("clip:rect(10px, 60px, 40px, 20px)"), Some((20, 10, 40, 30)));
        assert_eq!(left("clip:rect(auto, auto, auto, 50px)"), Some((50, 0, 50, 100)));
        assert_eq!(left("clip:rect(10px, auto, 40px, auto)"), Some((0, 10, 100, 30)));
        assert_eq!(left("clip:auto"), Some((0, 0, 100, 100)));
        // Neither is a shape if it is not written as one.
        assert_eq!(left("clip:rect(10px, 60px)"), Some((0, 0, 100, 100)));
        assert_eq!(left("clip-path:inset(10px 20px 30px 40px 50px)"), Some((0, 0, 100, 100)));
        // What is in the box is cut with it.
        let s = shot("<div class=a style='left:0;top:0;width:100px;height:100px;clip-path:inset(0 50px 0 0)'><div style='height:20px;background:#00f'></div></div>");
        assert_eq!(s.bounds(BLUE), Some((0, 0, 50, 20)));
    }
}
