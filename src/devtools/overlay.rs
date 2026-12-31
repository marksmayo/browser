//! What the tools draw over the page: the box of the element in hand, and the tracks and gaps of
//! flex and grid containers.

use super::*;
use crate::css::Display;
use crate::layout::LBox;

type Rect = (f32, f32, f32, f32);

const MARGIN: Color = Color { r: 246, g: 178, b: 107, a: 130 };
const BORDER: Color = Color { r: 255, g: 217, b: 102, a: 150 };
const PADDING: Color = Color { r: 147, g: 196, b: 125, a: 140 };
const CONTENT: Color = Color { r: 111, g: 168, b: 220, a: 130 };
const LINES: Color = Color { r: 127, g: 50, b: 200, a: 220 };
const GAPS: Color = Color { r: 127, g: 50, b: 200, a: 50 };

/// "flex" or "grid", if the box lays out what is in it that way.
pub(super) fn container(b: &LBox) -> &'static str {
    match b.style.display {
        Display::Flex | Display::InlineFlex => "flex",
        Display::Grid | Display::InlineGrid => "grid",
        _ => "",
    }
}

struct Over<'a> {
    c: &'a mut Canvas,
    fonts: &'a mut Fonts,
    font: usize,
    scroll: f32,
}

impl Over<'_> {
    fn fill(&mut self, r: Rect, c: Color) {
        if r.2 > r.0 && r.3 > r.1 {
            self.c.fill_rect(r.0, r.1 - self.scroll, r.2, r.3 - self.scroll, c);
        }
    }

    /// The part of `outer` that is not in `inner`.
    fn ring(&mut self, outer: Rect, inner: Rect, c: Color) {
        for r in [(outer.0, outer.1, outer.2, inner.1), (outer.0, inner.3, outer.2, outer.3), (outer.0, inner.1, inner.0, inner.3), (inner.2, inner.1, outer.2, inner.3)] {
            self.fill(r, c);
        }
    }

    fn frame(&mut self, r: Rect, c: Color) {
        self.ring(r, (r.0 + 1.0, r.1 + 1.0, r.2 - 1.0, r.3 - 1.0), c);
    }

    /// A few words on a ground of their own, their middle at `x`.
    fn tag(&mut self, x: f32, y: f32, text: &str, ground: Color) {
        let w = self.fonts.measure(self.font, 10.0, text) + 6.0;
        let (vw, _) = self.c.size();
        let x = (x - w / 2.0).min(vw - w).max(0.0);
        self.fill((x, y, x + w, y + 13.0), ground);
        self.c.text(self.fonts, self.font, 10.0, x + 3.0, y + 10.0 - self.scroll, text, Color::WHITE, 0.0);
    }

    /// The lines between the tracks of a grid with their numbers, and its gaps.
    fn grid(&mut self, b: &LBox) {
        let Some([cols, rows]) = crate::layout::shown_tracks(b) else { return };
        let end = |t: &[(f32, f32)], from: f32| t.last().map_or(from, |l| l.1);
        let start = |t: &[(f32, f32)], from: f32| t.first().map_or(from, |l| l.0);
        let (y0, y1) = (start(&rows, b.y), end(&rows, b.y + b.h));
        let (x0, x1) = (cols.iter().map(|c| c.0).fold(f32::MAX, f32::min).min(b.x + b.w), cols.iter().map(|c| c.1).fold(b.x, f32::max));
        for w in cols.windows(2) {
            // From right to left the columns stand the other way round.
            let (a, b) = if w[0].0 <= w[1].0 { (w[0].1, w[1].0) } else { (w[1].1, w[0].0) };
            self.fill((a, y0, b, y1), GAPS);
        }
        for w in rows.windows(2) {
            self.fill((x0, w[0].1, x1, w[1].0), GAPS);
        }
        let numbered = cols.len() + rows.len() < 100;
        for (i, c) in cols.iter().enumerate() {
            self.fill((c.0, y0, c.0 + 1.0, y1), LINES);
            self.fill((c.1 - 1.0, y0, c.1, y1), LINES);
            if numbered {
                let back = cols.last().is_some_and(|l| l.0 < cols[0].0);
                self.tag(if back { c.1 } else { c.0 }, y0 - 13.0, &(i + 1).to_string(), LINES);
                if i + 1 == cols.len() {
                    self.tag(if back { c.0 } else { c.1 }, y0 - 13.0, &(i + 2).to_string(), LINES);
                }
            }
        }
        for (i, r) in rows.iter().enumerate() {
            self.fill((x0, r.0, x1, r.0 + 1.0), LINES);
            self.fill((x0, r.1 - 1.0, x1, r.1), LINES);
            if numbered {
                self.tag(x0 - 8.0, r.0 - 6.0, &(i + 1).to_string(), LINES);
                if i + 1 == rows.len() {
                    self.tag(x0 - 8.0, r.1 - 6.0, &(i + 2).to_string(), LINES);
                }
            }
        }
    }

    /// The items of a flex container, and the room there is around them.
    fn flex(&mut self, b: &LBox) {
        let own = (b.x, b.y, b.x + b.w, b.y + b.h);
        self.frame(own, LINES);
        let row = matches!(b.style.flex_direction, crate::css::FlexDir::Row | crate::css::FlexDir::RowReverse);
        let mut items: Vec<Rect> = b.children.iter().filter(|c| !c.style.is_abs()).map(|c| c.border_box()).collect();
        // Along the line they stand in, whichever way it runs; the next line begins where one is not past the last.
        let (from, to) = if row { (own.0, own.2) } else { (own.1, own.3) };
        let along = |r: &Rect| if row { (r.0, r.2) } else { (r.1, r.3) };
        if matches!(b.style.flex_direction, crate::css::FlexDir::RowReverse | crate::css::FlexDir::ColumnReverse) != (row && b.style.rtl) {
            items.reverse();
        }
        let mut lines: Vec<Vec<Rect>> = Vec::new();
        for r in items {
            self.frame(r, LINES);
            match lines.last_mut() {
                Some(l) if along(&r).0 >= along(l.last().unwrap()).1 - 0.5 => l.push(r),
                _ => lines.push(vec![r]),
            }
        }
        for l in lines {
            let (a, b) = if row { (l.iter().map(|r| r.1).fold(f32::MAX, f32::min), l.iter().map(|r| r.3).fold(f32::MIN, f32::max)) } else { (l.iter().map(|r| r.0).fold(f32::MAX, f32::min), l.iter().map(|r| r.2).fold(f32::MIN, f32::max)) };
            let mut at = from;
            for r in l.iter().map(along).chain([(to, to)]) {
                self.fill(if row { (at, a, r.0, b) } else { (a, at, b, r.0) }, GAPS);
                at = r.1;
            }
        }
    }
}

/// Mark the element in hand on the page as painted, its margin, border, padding and content, and
/// the containers whose lines are to be seen.
pub fn overlay(canvas: &mut Canvas, fonts: &mut Fonts, page: &Page, scroll: f32) {
    if !OPEN.with(|o| o.get()) {
        return;
    }
    let (chosen, outlined) = state(|s| (s.selected.filter(|_| s.pane == Pane::Elements), s.outlined.clone()));
    if chosen.is_none() && outlined.is_empty() {
        return;
    }
    let Some(root) = page.root.as_ref() else { return };
    let font = fonts.resolve(&["Segoe UI", "Helvetica Neue", "DejaVu Sans", "sans-serif"].map(str::to_string), 400, false);
    let mut over = Over { c: canvas, fonts, font, scroll };
    let there = |n: NodeId| n < page.dom.nodes.len();
    let more = chosen.filter(|n| !outlined.contains(n));
    for n in outlined.into_iter().chain(more).filter(|n| there(*n)) {
        // Lines are drawn where the box was laid out: not for one that is turned or made larger.
        let Some(b) = crate::layout::box_of(root, n) else { continue };
        let shown = crate::layout::rect_of(root, &page.dom, n).map(|r| r[0]);
        if shown.is_none_or(|r| (r.0 - b.border_box().0).abs() > 0.5 || (r.3 - b.border_box().3).abs() > 0.5) {
            continue;
        }
        match container(b) {
            "grid" => over.grid(b),
            "flex" => over.flex(b),
            _ => {}
        }
    }
    let Some(n) = chosen.filter(|n| there(*n)) else { return };
    let Some([border, padding]) = crate::layout::rect_of(root, &page.dom, n) else { return };
    let b = crate::layout::box_of(root, n);
    let grow = |r: Rect, by: [f32; 4]| (r.0 - by[3].max(0.0), r.1 - by[0].max(0.0), r.2 + by[1].max(0.0), r.3 + by[2].max(0.0));
    let shrink = |r: Rect, by: [f32; 4]| (r.0 + by[3], r.1 + by[0], (r.2 - by[1]).max(r.0 + by[3]), (r.3 - by[2]).max(r.1 + by[0]));
    let margin = b.map_or(border, |b| grow(border, margins(b)));
    let content = b.map_or(padding, |b| shrink(padding, b.p));
    over.ring(margin, border, MARGIN);
    over.ring(border, padding, BORDER);
    over.ring(padding, content, PADDING);
    // The inside of a container is left clear, or its lines would not be seen.
    if b.is_none_or(|b| container(b).is_empty()) {
        over.fill(content, CONTENT);
    }
    // What it is and how large, under it, or over it where there is no room under it.
    let round = |v: f32| (v * 10.0).round() / 10.0;
    let words = format!("{}  {} \u{d7} {}", label(&page.dom, n), round(border.2 - border.0), round(border.3 - border.1));
    let (_, vh) = over.c.size();
    let y = if margin.3 + 17.0 - scroll <= vh { margin.3 + 3.0 } else { (margin.1 - 16.0).max(scroll) };
    let w = over.fonts.measure(font, 10.0, &words) + 6.0;
    over.tag(margin.0 + w / 2.0, y, &words, Color { r: 40, g: 44, b: 52, a: 235 });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_of_containers_are_marked_on_the_page() {
        let url = Url::parse("http://site.example/").unwrap();
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        new_page(&url);
        let html = "<!DOCTYPE html><style>body{margin:0} div{width:300px;position:absolute;left:50px} #g{top:50px;display:grid;grid-template-columns:100px 80px;gap:20px;justify-content:center} #f{top:200px;display:flex;justify-content:space-between} i{width:60px;height:40px}</style><div id=g><i></i><i></i><i></i></div><div id=f><i></i><i></i></div>";
        let mut page = Page::build(&url, html, &mut net, &mut fonts, 400.0, 300.0, true);
        page.layout(&mut net, &mut fonts, 400.0, 300.0);
        let (g, f) = (query(&page.dom, "#g").unwrap(), query(&page.dom, "#f").unwrap());
        let root = page.root.as_ref().unwrap();
        assert_eq!(crate::layout::shown_tracks(crate::layout::box_of(root, g).unwrap()).unwrap(), [vec![(100.0, 200.0), (220.0, 300.0)], vec![(50.0, 90.0), (110.0, 150.0)]]);
        let mut told = Vec::new();
        answer(Ask::Open(Pane::Console), Some(&mut page), &mut net, &mut fonts, &mut told);
        let mut paint = |page: &mut Page, net: &mut Net, asks: Vec<Ask>| {
            for a in asks {
                answer(a, Some(page), net, &mut fonts, &mut told);
            }
            let mut c = Canvas::new(400, 300);
            overlay(&mut c, &mut fonts, page, 0.0);
            move |x: usize, y: usize| c.px[y * 400 + x] != 0xFFFF_FFFF
        };
        let none = paint(&mut page, &mut net, Vec::new());
        assert!(!none(210, 70));
        // Kept on the page whatever pane shows: the gaps are tinted and the tracks have edges, but their insides are clear.
        let at = paint(&mut page, &mut net, vec![Ask::Outline(g), Ask::Outline(f)]);
        assert!(at(210, 70) && at(150, 100) && at(100, 70) && !at(150, 70) && !at(70, 70));
        // The room between the items of a line, and the edges of the items.
        assert!(at(200, 220) && at(50, 220) && !at(80, 220) && !at(320, 220));
        let at = paint(&mut page, &mut net, vec![Ask::Outline(g)]);
        assert!(!at(210, 70) && at(200, 220));
        assert_eq!(inspect(&page, &mut net, f).container, "flex");
        assert!(inspect(&page, &mut net, f).outlined && !inspect(&page, &mut net, g).outlined);
    }
}
