//! The bar for finding text in the page: a line that is edited like any other, how it is to be
//! looked for, which of the places is in hand, and the marks along the scroll bar.

use super::omnibox::{draw_line, index_at, Line};
use super::*;
use crate::find::Ask;

const W: f32 = 420.0;
const H: f32 = 36.0;
/// How wide each of its buttons is.
const BUTTON: f32 = 28.0;
/// More than this that is selected in the page is not taken for what is looked for.
const MOST: usize = 250;

#[derive(Default)]
pub(super) struct Bar {
    pub text: String,
    pub line: Line,
    pub case: bool,
    pub words: bool,
    /// It has the keyboard; otherwise the page has.
    pub focus: bool,
    /// The places, as shares of the height of the page.
    pub marks: Vec<f32>,
    /// What is selected in the page has been asked for, to begin with.
    asked: bool,
}

/// The buttons at its end, from the left.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Button {
    Case,
    Words,
    Back,
    On,
    Close,
}

const BUTTONS: [Button; 5] = [Button::Case, Button::Words, Button::Back, Button::On, Button::Close];

impl Bar {
    fn ask(&self) -> Ask {
        Ask { text: self.text.clone(), case: self.case, words: self.words }
    }
}

type Rect = (f32, f32, f32, f32);

impl App {
    /// The bar has the keyboard.
    pub(super) fn finding(&self) -> bool {
        !self.editing && self.tabs[self.active].find.as_ref().is_some_and(|b| b.focus)
    }

    /// Open the bar for finding text in the page, with what is selected there or was last looked for.
    pub(super) fn find(&mut self) {
        if self.editing {
            self.sync_address();
        }
        let tab = self.tab();
        let last = tab.sought.clone();
        let bar = tab.find.get_or_insert_with(|| Bar { text: last, ..Bar::default() });
        (bar.focus, bar.asked) = (true, true);
        let text = bar.text.clone();
        bar.line.all(&text);
        tab.remote.send(Cmd::Picked);
        if !text.is_empty() {
            self.seek(0);
        }
        self.redraw();
    }

    /// What is selected in the page, which was asked for when the bar was opened.
    pub(super) fn find_picked(&mut self, i: usize, text: String) {
        let Some(bar) = self.tabs[i].find.as_mut().filter(|b| b.asked) else { return };
        bar.asked = false;
        let text = text.trim();
        if text.is_empty() || text.contains('\n') || text.chars().count() > MOST || text == bar.text {
            return;
        }
        bar.text = text.to_string();
        let text = bar.text.clone();
        bar.line.all(&text);
        self.seek_in(i, 0);
        self.redraw();
    }

    /// Look in the page for what the find bar holds, or go on to the next place or back to the last.
    pub(super) fn seek(&mut self, step: i32) {
        self.seek_in(self.active, step);
    }

    pub(super) fn seek_in(&mut self, i: usize, step: i32) {
        let tab = &mut self.tabs[i];
        let ask = tab.find.as_ref().map(Bar::ask).unwrap_or_default();
        if ask.text.is_empty() {
            tab.found = (0, 0);
            if let Some(b) = &mut tab.find {
                b.marks.clear();
            }
        } else {
            tab.sought = ask.text.clone();
        }
        tab.remote.send(Cmd::Find { ask, step });
    }

    /// Put the bar away. The place in hand is left selected in the page.
    pub(super) fn find_close(&mut self) {
        let tab = self.tab();
        tab.find = None;
        tab.found = (0, 0);
        tab.remote.send(Cmd::FindDone);
        self.redraw();
    }

    /// Cut, copy, paste or select all in the bar.
    pub(super) fn find_edit(&mut self, what: Edit) {
        let Some(b) = &mut self.tabs[self.active].find else { return };
        b.asked = false;
        if b.line.edit(&mut b.text, what, &mut self.clip) {
            self.seek(0);
        }
    }

    /// A key went down while the bar has the keyboard. Answers whether it was for the bar.
    pub(super) fn find_key(&mut self, key: &Key, text: Option<&str>) -> bool {
        let (ctrl, alt, shift) = (self.mods.control_key() || self.mods.super_key(), self.mods.alt_key(), self.mods.shift_key());
        let onward = if shift { -1 } else { 1 };
        if matches!(key, Key::Named(NamedKey::F3)) || ctrl && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("g")) {
            // These go on also while the page has the keyboard.
            match self.tabs[self.active].find {
                Some(_) => self.seek(onward),
                None => self.find(),
            }
            return true;
        }
        if !self.finding() {
            return false;
        }
        match key {
            Key::Named(NamedKey::Escape) => self.find_close(),
            Key::Named(NamedKey::Enter) => self.seek(onward),
            _ if alt => return false,
            _ => {
                let Some(b) = &mut self.tabs[self.active].find else { return false };
                match b.line.key(&mut b.text, key, text, ctrl, shift) {
                    None => return false,
                    Some(changed) => {
                        b.asked = false;
                        if changed {
                            self.seek(0);
                        }
                    }
                }
            }
        }
        self.redraw();
        true
    }

    pub(super) fn find_rect(&self) -> Option<Rect> {
        self.tabs[self.active].find.as_ref()?;
        let s = self.scale;
        let (x1, y0) = (self.canvas.w as f32 - 16.0 * s, self.chrome() + 8.0 * s);
        Some(((x1 - W * s).max(8.0 * s), y0, x1, y0 + H * s))
    }

    fn find_buttons(&self, r: Rect) -> [(Button, f32); 5] {
        let s = self.scale;
        let x = r.2 - 6.0 * s - BUTTONS.len() as f32 * BUTTON * s;
        std::array::from_fn(|i| (BUTTONS[i], x + (i as f32 + 0.5) * BUTTON * s))
    }

    /// Which of its buttons is at a point.
    fn find_button(&self, x: f32, y: f32) -> Option<Button> {
        let r = self.find_rect().filter(|r| y >= r.1 && y < r.3)?;
        self.find_buttons(r).into_iter().find(|b| (x - b.1).abs() <= BUTTON * self.scale / 2.0).map(|b| b.0)
    }

    pub(super) fn on_find(&self, x: f32, y: f32) -> bool {
        self.find_rect().is_some_and(|r| x >= r.0 && x < r.2 && y >= r.1 && y < r.3)
    }

    /// How many places there are, as the bar tells it.
    fn find_count(&self) -> String {
        let tab = &self.tabs[self.active];
        match tab.found {
            _ if tab.find.as_ref().is_none_or(|b| b.text.is_empty()) => String::new(),
            (_, 0) => "No matches".to_string(),
            (at, of) => format!("{at} of {of}"),
        }
    }

    /// Where the text of the line begins, and how much room it has.
    fn find_room(&mut self, r: Rect) -> (f32, f32) {
        let s = self.scale;
        let count = self.find_count();
        let end = self.find_buttons(r)[0].1 - BUTTON * s / 2.0 - self.fonts.measure(self.ui_font, 12.5 * s, &count) - 10.0 * s;
        let x = r.0 + 12.0 * s;
        (x, (end - x - 8.0 * s).max(20.0 * s))
    }

    fn find_at(&mut self, r: Rect) -> usize {
        let (x0, room) = self.find_room(r);
        let (font, size_px, x) = (self.ui_font, 13.5 * self.scale, self.cursor.0 - x0);
        let Some(b) = &self.tabs[self.active].find else { return 0 };
        index_at(&mut self.fonts, font, size_px, &b.text, &b.line, room, x)
    }

    /// Something other than a key happened. Answers whether it was for the bar alone.
    pub(super) fn find_event(&mut self, event: &WindowEvent) -> bool {
        let Some(r) = self.find_rect().filter(|_| self.menu.is_none() && !self.pressing) else { return false };
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let at = (position.x as f32, position.y as f32);
                if self.tabs[self.active].find.as_ref().is_some_and(|b| b.line.dragging) {
                    self.cursor = at;
                    let to = self.find_at(r);
                    if let Some(b) = &mut self.tabs[self.active].find {
                        b.line.caret = to;
                    }
                    self.redraw();
                    return true;
                }
                let (was, is) = (self.on_find(self.cursor.0, self.cursor.1), self.on_find(at.0, at.1));
                if is {
                    if !was {
                        // The pointer is no longer over the page.
                        self.tabs[self.active].remote.send(Cmd::Leave);
                        (self.hover, self.status) = (Hit::None, None);
                    }
                    self.cursor = at;
                    let icon = if self.find_button(at.0, at.1).is_some() { CursorIcon::Default } else { CursorIcon::Text };
                    if let Some(w) = &self.window {
                        w.set_cursor(icon);
                    }
                }
                if is || was {
                    self.redraw();
                }
                is
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
                let (x, y) = self.cursor;
                if !self.on_find(x, y) {
                    // Whatever is pressed elsewhere has the keyboard.
                    if let Some(b) = &mut self.tabs[self.active].find {
                        b.focus = false;
                    }
                    return false;
                }
                if self.editing {
                    self.sync_address();
                }
                if let Some(b) = &mut self.tabs[self.active].find {
                    (b.focus, b.asked) = (true, false);
                }
                let pressed = self.find_button(x, y);
                match (button, pressed) {
                    (MouseButton::Left, Some(b)) => self.find_press(b),
                    (MouseButton::Left, None) => {
                        let now = std::time::Instant::now();
                        let again = self.last_press.filter(|(t, p, _)| now - *t < std::time::Duration::from_millis(500) && (p.0 - x).abs() < 4.0 && (p.1 - y).abs() < 4.0);
                        let clicks = again.map_or(1, |p| p.2 + 1);
                        self.last_press = Some((now, (x, y), clicks));
                        let (at, extend) = (self.find_at(r), self.mods.shift_key());
                        if let Some(Bar { text, line, .. }) = &mut self.tabs[self.active].find {
                            match clicks {
                                1 => {
                                    line.caret = at;
                                    if !extend {
                                        line.anchor = at;
                                    }
                                    line.dragging = true;
                                }
                                2 => line.word_at(text, at),
                                _ => line.all(text),
                            }
                        }
                    }
                    (MouseButton::Right, None) => {
                        self.spot = Default::default();
                        self.open_at(menu::line_context(), self.cursor, false);
                    }
                    _ => {}
                }
                self.redraw();
                true
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => self.tabs[self.active].find.as_mut().is_some_and(|b| std::mem::take(&mut b.line.dragging)),
            _ => false,
        }
    }

    fn find_press(&mut self, b: Button) {
        let Some(bar) = &mut self.tabs[self.active].find else { return };
        match b {
            Button::Case => bar.case = !bar.case,
            Button::Words => bar.words = !bar.words,
            Button::Back => return self.seek(-1),
            Button::On => return self.seek(1),
            Button::Close => return self.find_close(),
        }
        self.seek(0);
    }

    /// Mark along the scroll bar how far down the places are, in a track from `top` of the height `h`.
    pub(super) fn find_marks(&mut self, x1: f32, top: f32, h: f32) {
        let (s, tab) = (self.scale, &self.tabs[self.active]);
        let Some(b) = &tab.find else { return };
        for m in &b.marks {
            let y = (top + m * (h - 4.0 * s)).round();
            self.canvas.fill_rect(x1 - 11.0 * s, y, x1 - 1.0 * s, y + (2.0 * s).round().max(1.0), Color { a: 200, ..EMBER });
        }
    }

    pub(super) fn find_draw(&mut self) {
        let Some(r) = self.find_rect() else { return };
        let (s, mid) = (self.scale, (r.1 + r.3) / 2.0);
        let count = self.find_count();
        let (x, room) = self.find_room(r);
        let buttons = self.find_buttons(r);
        let hover = self.find_button(self.cursor.0, self.cursor.1);
        let focus = self.finding();
        let (font, bold) = (self.ui_font, self.ui_bold);
        let tab = &self.tabs[self.active];
        let Some(bar) = &tab.find else { return };
        let (c, fonts) = (&mut self.canvas, &mut self.fonts);
        rrect(c, r.0 - 1.0 * s, r.1 - 1.0 * s, r.2 + 1.0 * s, r.3 + 1.0 * s, 9.0 * s, if focus { EMBER } else { RULE });
        rrect(c, r.0, r.1, r.2, r.3, 8.0 * s, Color::WHITE);
        let size_px = 13.5 * s;
        let base = mid + size_px * 0.36;
        let cw = fonts.measure(font, 12.5 * s, &count);
        c.text(fonts, font, 12.5 * s, buttons[0].1 - BUTTON * s / 2.0 - 6.0 * s - cw, base, &count, if tab.found.1 == 0 { EMBER } else { MUTED }, 0.0);
        let old = c.set_clip(r.0, r.1, x + room + 6.0 * s, r.3);
        if bar.text.is_empty() {
            c.text(fonts, font, size_px, x, base, "Find in page", FAINT, 0.0);
        }
        if focus {
            draw_line(c, fonts, font, size_px, (x, base, r.1 + 8.0 * s, r.3 - 8.0 * s, room), s, &bar.text, &bar.line, None);
        } else {
            c.text(fonts, font, size_px, x, base, &bar.text, TEXT, 0.0);
        }
        c.restore_clip(old);
        for (b, cx) in buttons {
            let on = match b {
                Button::Case => bar.case,
                Button::Words => bar.words,
                _ => false,
            };
            if on || hover == Some(b) {
                rrect(c, cx - 12.0 * s, mid - 12.0 * s, cx + 12.0 * s, mid + 12.0 * s, 5.0 * s, if on { EMBER_TINT } else { PAPER_HOVER });
            }
            let ink = if on { TEXT } else { MUTED };
            let arrow = |c: &mut Canvas, d: f32| {
                line(c, (cx - 4.5 * s, mid + 2.2 * d * s), (cx, mid - 2.2 * d * s), 1.6 * s, ink);
                line(c, (cx + 4.5 * s, mid + 2.2 * d * s), (cx, mid - 2.2 * d * s), 1.6 * s, ink);
            };
            let mut label = |c: &mut Canvas, t: &str| {
                let w = fonts.measure(bold, 11.5 * s, t);
                c.text(fonts, bold, 11.5 * s, cx - w / 2.0, mid + 4.0 * s, t, ink, 0.0);
                w
            };
            match b {
                Button::Case => drop(label(c, "Aa")),
                Button::Words => {
                    // A word between its two ends.
                    let w = label(c, "ab") / 2.0 + 1.5 * s;
                    c.fill_rect(cx - w, mid + 6.5 * s, cx + w, mid + 7.5 * s, ink);
                    c.fill_rect(cx - w, mid + 4.5 * s, cx - w + 1.0 * s, mid + 7.5 * s, ink);
                    c.fill_rect(cx + w - 1.0 * s, mid + 4.5 * s, cx + w, mid + 7.5 * s, ink);
                }
                Button::Back => arrow(c, 1.0),
                Button::On => arrow(c, -1.0),
                Button::Close => cross(c, cx, mid, 4.0 * s, 1.5 * s, ink),
            }
        }
    }
}
