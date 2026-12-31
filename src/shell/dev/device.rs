//! Showing the page as in a window of another size: it is laid out for that size, and drawn
//! smaller where there is not the room for it.

use super::*;

/// Sizes that windows have, small to large.
const SIZES: [(u32, u32); 10] = [(320, 568), (360, 740), (375, 667), (390, 844), (412, 915), (768, 1024), (1024, 768), (1280, 800), (1440, 900), (1920, 1080)];

fn words(room: (f32, f32)) -> String {
    format!("{} x {}", room.0, room.1)
}

/// Read a size as typed: two numbers with something between them.
fn read(text: &str) -> Option<(f32, f32)> {
    let mut it = text.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse::<f32>().ok());
    let size = (it.next()??, it.next()??);
    (it.next().is_none() && [size.0, size.1].iter().all(|v| (50.0..=8000.0).contains(v))).then_some(size)
}

/// The arrows in the field go through the sizes known.
pub(super) fn step(e: &mut Edit, down: bool) {
    let now = read(&e.text);
    let at = SIZES.iter().position(|s| Some((s.0 as f32, s.1 as f32)) == now);
    let n = SIZES.len();
    let next = match at {
        None => 0,
        Some(i) if down => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
    };
    e.text = format!("{} x {}", SIZES[next].0, SIZES[next].1);
    e.caret = e.text.chars().count();
}

/// Where in the bar: the button, the size beside it while it is on, and what turns it on its side.
fn places(g: &Geom) -> [(f32, f32); 3] {
    let s = g.s;
    let x = g.w - 102.0 * s;
    [(x - 10.0 * s, x + 10.0 * s), (x - 134.0 * s, x - 38.0 * s), (x - 34.0 * s, x - 12.0 * s)]
}

impl App {
    /// The size the page of a tab is to take its window to have, if the tools say so.
    pub(in crate::shell) fn dev_room(&self, i: usize) -> Option<(f32, f32)> {
        self.tabs[i].dev.as_ref()?.room
    }

    /// A press on the bar at `x`. Answers whether it was for this.
    pub(super) fn device_press(&mut self, g: &Geom, x: f32) -> bool {
        let [button, size, turn] = places(g);
        let within = |r: (f32, f32)| x >= r.0 && x < r.1;
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return false };
        p.focus = true;
        if within(button) {
            p.edit = None;
            p.room = if p.room.is_some() { None } else { Some((SIZES[2].0 as f32, SIZES[2].1 as f32)) };
        } else if let Some(room) = p.room.filter(|_| within(size)) {
            let text = words(room);
            p.edit = Some(Edit { what: What::Room, caret: text.chars().count(), text });
        } else if let Some((w, h)) = p.room.filter(|_| within(turn)) {
            p.edit = None;
            p.room = Some((h, w));
        } else {
            return false;
        }
        self.send_view(self.active);
        self.redraw();
        true
    }

    pub(super) fn device_commit(&mut self, text: &str) {
        if let (Some(size), Some(p)) = (read(text), self.tabs[self.active].dev.as_mut()) {
            p.room = Some(size);
            self.send_view(self.active);
        }
    }
}

pub(super) fn draw_device(pen: &mut Pen, g: &Geom, p: &Panel) {
    let s = g.s;
    let [button, size, turn] = places(g);
    let (cx, cy) = ((button.0 + button.1) / 2.0, (g.top + g.body) / 2.0);
    let on = p.room.is_some();
    if on {
        pen.c.fill_circle(cx, cy, 10.0 * s, EMBER_TINT);
    }
    // A small screen held upright.
    let ink = if on { EMBER } else { MUTED };
    rrect(pen.c, cx - 4.0 * s, cy - 6.5 * s, cx + 4.0 * s, cy + 6.5 * s, 1.8 * s, ink);
    rrect(pen.c, cx - 2.7 * s, cy - 4.8 * s, cx + 2.7 * s, cy + 3.6 * s, 0.6 * s, if on { EMBER_TINT } else { PAPER });
    let Some(room) = p.room else { return };
    let e = p.edit.as_ref().filter(|e| e.what == What::Room);
    let text = e.map_or(words(room), |e| e.text.clone());
    pen.field(size.0 + 4.0 * s, cy - 9.0 * s, size.1, 18.0 * s, &text, e.map(|e| e.caret), "");
    // An arrow round a corner: on its side.
    let tx = (turn.0 + turn.1) / 2.0;
    arc(pen.c, tx, cy, 4.6 * s, -60.0, 210.0, 1.4 * s, MUTED);
    pen.c.fill_poly(&[(tx + 0.4 * s, cy - 6.6 * s), (tx + 5.0 * s, cy - 5.6 * s), (tx + 1.4 * s, cy - 1.6 * s)], MUTED);
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    #[test]
    fn a_page_is_shown_as_in_a_window_of_another_size() {
        crate::devtools::watch_all();
        let mut app = living("<!DOCTYPE html><title>Room</title><style>body{margin:0} @media (max-width: 500px) { p { color: red } }</style><p>text</p>");
        named(&mut app, NamedKey::F12);
        app.dev_wait();
        let whole = app.viewport();
        let g = app.dev_geom().unwrap();
        let [button, size, turn] = places(&g).map(|r| (r.0 + r.1) / 2.0);
        press(&mut app, button, g.top + 12.0);
        app.dev_wait();
        // It is laid out for the size chosen, and drawn small enough to be seen whole.
        assert_eq!(app.viewport(), (375.0, 667.0));
        assert!((app.page_scale(0) - whole.1 / 667.0).abs() < 0.01, "{}", app.page_scale(0));
        assert_eq!(asked(&mut app, "innerWidth + ' ' + innerHeight + ' ' + getComputedStyle(document.querySelector('p')).color"), "\"375 667 rgb(255, 0, 0)\"");
        app.render(900, 700);
        // On its side.
        press(&mut app, turn, g.top + 12.0);
        app.dev_wait();
        assert_eq!(asked(&mut app, "innerWidth"), "667");
        // A size typed, or gone to with the arrows.
        press(&mut app, size, g.top + 12.0);
        for _ in 0..9 {
            named(&mut app, NamedKey::Backspace);
        }
        typed(&mut app, "500x400");
        app.render(900, 700);
        named(&mut app, NamedKey::Enter);
        app.dev_wait();
        assert_eq!(app.viewport(), (500.0, 400.0));
        press(&mut app, size, g.top + 12.0);
        named(&mut app, NamedKey::ArrowDown);
        named(&mut app, NamedKey::ArrowDown);
        named(&mut app, NamedKey::Enter);
        assert_eq!(app.viewport(), (360.0, 740.0));
        // The button gives the page its window back, and so does putting the tools away.
        press(&mut app, button, g.top + 12.0);
        assert_eq!(app.viewport(), whole);
        press(&mut app, button, g.top + 12.0);
        named(&mut app, NamedKey::F12);
        assert_eq!((app.viewport().0, app.page_scale(0)), (900.0, 1.0));
        assert_eq!((read("10 x 20"), read("300 \u{d7} 400"), read("300"), read("a x b")), (None, Some((300.0, 400.0)), None, None));
    }
}
