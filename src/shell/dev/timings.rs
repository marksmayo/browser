//! The timings pane: what the page's thread was busy with and when, a lane for each kind of
//! work, with what took longest and what the page is made of.

use super::*;
use crate::devtools::{Span, time_text};

const RANGES: [&str; 3] = ["Load", "Last 10 s", "All"];

fn ranges(fonts: &mut Fonts, ui: usize, g: &Geom) -> Vec<(usize, f32, f32)> {
    let mut x = 6.0 * g.s;
    RANGES
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let w = fonts.measure(ui, 11.5 * g.s, name) + 14.0 * g.s;
            let at = (i, x, x + w);
            x += w + 2.0 * g.s;
            at
        })
        .collect()
}

fn ink(kind: &str) -> Color {
    match kind {
        "Fetching" => Color { r: 170, g: 200, b: 235, a: 255 },
        "Parsing" => BLUE,
        "Scripts" => Color { r: 232, g: 170, b: 20, a: 255 },
        "Styles" => PURPLE,
        "Layout" => Color { r: 144, g: 103, b: 198, a: 255 },
        _ => GREEN,
    }
}

/// From when to when is shown: up to the first picture of the page and a little more, the last while, or everything.
fn span_of(spans: &[Span], range: usize) -> (f64, f64) {
    let end = spans.iter().map(|x| x.at + x.ms).fold(1.0, f64::max);
    match range {
        0 => (0.0, spans.iter().find(|x| x.kind == "Painting").map_or(end, |x| (x.at + x.ms) * 1.1)),
        1 => ((end - 10_000.0).max(0.0), end),
        _ => (0.0, end),
    }
}

impl App {
    pub(super) fn timings_press(&mut self, g: Geom, x: f32, y: f32) {
        let hit = ranges(&mut self.fonts, self.ui_font, &g).into_iter().find(|r| y < g.body + g.line && x >= r.1 && x < r.2);
        if let (Some((i, ..)), Some(p)) = (hit, self.tabs[self.active].dev.as_mut()) {
            (p.range, p.time_top) = (i, 0);
        }
    }
}

pub(super) fn draw_timings(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let top = g.body + g.line;
    pen.c.fill_rect(0.0, g.body, g.w, top, PAPER);
    pen.c.fill_rect(0.0, top - 1.0, g.w, top, RULE);
    for (i, x0, x1) in ranges(pen.fonts, pen.ui, g) {
        if i == p.range {
            rrect(pen.c, x0, g.body + 2.0 * s, x1, top - 2.0 * s, 3.0 * s, EMBER_TINT);
        }
        pen.label(x0 + 7.0 * s, g.body, RANGES[i], if i == p.range { TEXT } else { MUTED }, false);
    }
    let Some(t) = &p.timings else { return };
    let (from, to) = span_of(&t.spans, p.range);
    let seen: Vec<&Span> = t.spans.iter().filter(|x| x.at + x.ms >= from && x.at <= to).collect();
    if seen.is_empty() {
        pen.label(12.0 * s, top + 4.0 * s, "Work is timed from now on. Load the page again (F5) to see how its load went.", MUTED, false);
    }
    // The lanes, with a scale over them.
    let (x0, x1) = (150.0 * s, g.w - 16.0 * s);
    let at = |ms: f64| x0 + ((ms - from) / (to - from).max(0.001)) as f32 * (x1 - x0);
    for k in 0..=4 {
        let ms = from + (to - from) * k as f64 / 4.0;
        let x = at(ms);
        pen.c.fill_rect(x, top + g.line, x + 1.0, top + 7.0 * g.line, RULE);
        let text = time_text(ms);
        let w = pen.label_width(&text);
        pen.label((x - w / 2.0).min(g.w - w - 6.0 * s), top, &text, MUTED, false);
    }
    for (k, kind) in crate::devtools::WORK.iter().enumerate() {
        let y = top + (k + 1) as f32 * g.line;
        let mine = || seen.iter().filter(|x| x.kind == *kind);
        pen.label(12.0 * s, y, kind, TEXT, false);
        let sum = time_text(mine().map(|x| x.ms).sum());
        let w = pen.label_width(&sum);
        pen.label(x0 - w - 10.0 * s, y, &sum, MUTED, false);
        for x in mine() {
            let (a, b) = (at(x.at).max(x0), at(x.at + x.ms).min(x1));
            pen.c.fill_rect(a, y + g.line * 0.2, b.max(a + 1.0), y + g.line * 0.8, ink(kind));
        }
    }
    // Under them on one side what took longest, on the other what the page is made of.
    let y0 = top + (crate::devtools::WORK.len() + 1) as f32 * g.line + 4.0 * s;
    pen.c.fill_rect(0.0, y0, g.w, y0 + g.line, PAPER);
    pen.label(12.0 * s, y0, "What took longest", TEXT, true);
    let side = g.side();
    pen.label(side + 12.0 * s, y0, "The page", TEXT, true);
    let list = y0 + g.line;
    let mut long = seen;
    long.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    long.truncate(100);
    let rows = (((g.bottom - list) / g.line) as usize).max(1);
    p.time_top = p.time_top.min(long.len().max(t.facts.len()).saturating_sub(rows));
    let old = pen.c.set_clip(0.0, list, side - 8.0 * s, g.bottom);
    for (i, x) in long.iter().skip(p.time_top).take(rows + 1).enumerate() {
        let y = list + i as f32 * g.line;
        pen.c.fill_rect(12.0 * s, y + g.line * 0.3, 20.0 * s, y + g.line * 0.72, ink(x.kind));
        pen.code(28.0 * s, y, &time_text(x.ms), TEXT);
        pen.code(100.0 * s, y, &format!("{} at {}  {}", x.kind, time_text(x.at), x.what), MUTED);
    }
    pen.c.restore_clip(old);
    for (i, (name, value)) in t.facts.iter().skip(p.time_top).take(rows + 1).enumerate() {
        let y = list + i as f32 * g.line;
        let w = pen.code(side + 12.0 * s, y, name, BROWN);
        pen.code(side + 12.0 * s + w, y, &format!(": {value}"), TEXT);
    }
    pen.thumb(g.w, list, g.bottom, p.time_top, rows, long.len().max(t.facts.len()));
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    #[test]
    fn what_the_page_was_busy_with_is_shown_in_lanes() {
        crate::devtools::watch_all();
        let mut app = living(&format!("<!DOCTYPE html><title>Busy</title>{}<script>let t = Date.now(); while (Date.now() - t < 30);</script>", "<p class=a>text <b>and</b> more</p>".repeat(400)));
        named(&mut app, NamedKey::F12);
        let g = show(&mut app, Pane::Timings);
        let t = panel(&app).timings.as_ref().unwrap();
        let of = |kind: &str| t.spans.iter().filter(|x| x.kind == kind).map(|x| x.ms).sum::<f64>();
        assert!(of("Scripts") >= 28.0, "{:?}", t.spans);
        assert!(of("Layout") > 0.0 && of("Painting") > 0.0 && of("Styles") > 0.0 && of("Parsing") > 0.0, "{:?}", t.spans);
        assert!(t.facts.iter().any(|f| f.0 == "nodes" && f.1.parse::<usize>().unwrap() > 5), "{:?}", t.facts);
        app.render(900, 700);
        let last = ranges(&mut app.fonts, app.ui_font, &g)[2];
        press(&mut app, last.1 + 3.0, g.body + 4.0);
        assert_eq!(panel(&app).range, 2);
        app.render(900, 700);
    }

    #[test]
    fn the_load_ends_a_little_after_the_first_picture() {
        let span = |kind, at, ms| Span { kind, what: String::new(), at, ms };
        let all = [span("Scripts", 0.0, 50.0), span("Painting", 90.0, 10.0), span("Scripts", 29_000.0, 1000.0)];
        assert!((span_of(&all, 0).1 - 110.0).abs() < 1e-9);
        assert_eq!(span_of(&all, 1), (20_000.0, 30_000.0));
        assert_eq!(span_of(&all, 2), (0.0, 30_000.0));
    }
}
