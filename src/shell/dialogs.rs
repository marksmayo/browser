//! What pages ask with `alert`, `confirm` and `prompt`, in the window (see `crate::dialogs`).
//!
//! A dialog belongs to its tab. It shows while the tab does, over the page, which waits and hears
//! of no key or button meanwhile; the tabs, the address and the menus work as ever. In a tab that
//! is not on show it waits to be looked at, and a mark in the tab strip says so. Closing the tab or
//! going elsewhere in it does away with the dialog.

use super::omnibox::{draw_line, index_at, Line};
use super::*;
use crate::dialogs::{Answer, Ask, Kind};

const W: f32 = 440.0;
/// The edge within the panel, and how high a line of the message is.
const PAD: f32 = 18.0;
const ROW: f32 = 19.0;
/// How many lines of a message show at once, where there is the room.
const MOST: usize = 18;
/// How long a dialog is on show before it can be said yes to: what the user was in the middle of
/// pressing is not an answer.
const SOON: std::time::Duration = std::time::Duration::from_millis(500);

type Rect = (f32, f32, f32, f32);

/// The parts that Tab goes through.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Field,
    Stop,
    Ok,
    Cancel,
}

pub(super) struct Dialog {
    ask: Ask,
    /// What is in the field of a `prompt`.
    text: String,
    line: Line,
    /// The part that has the keyboard, and the one under the pointer.
    at: Part,
    hover: Option<Part>,
    /// The page is to ask nothing more.
    stop: bool,
    /// When it was first drawn.
    since: Option<std::time::Instant>,
    /// The message in lines as wide as the panel, and for what width and scale they were made.
    lines: Vec<String>,
    made: (f32, f32),
    /// The line the message is scrolled to.
    top: usize,
}

impl Dialog {
    fn new(ask: Ask) -> Dialog {
        let (text, mut line) = (ask.value.clone(), Line::default());
        line.all(&text);
        let at = if ask.kind == Kind::Prompt { Part::Field } else { Part::Ok };
        Dialog { ask, text, line, at, hover: None, stop: false, since: None, lines: Vec::new(), made: (0.0, 0.0), top: 0 }
    }

    /// What is in its field, and the line it is edited as.
    pub fn typed(&mut self) -> (&mut String, &mut Line) {
        (&mut self.text, &mut self.line)
    }

    fn parts(&self) -> Vec<Part> {
        let all = [(Part::Field, self.ask.kind == Kind::Prompt), (Part::Stop, self.ask.stops), (Part::Ok, true), (Part::Cancel, self.ask.kind != Kind::Alert)];
        all.into_iter().filter(|p| p.1).map(|p| p.0).collect()
    }

    /// It has been there for long enough to be answered.
    fn ready(&self) -> bool {
        self.since.is_some_and(|t| t.elapsed() >= SOON)
    }

    /// Who is asking: what the address says, not what the page does.
    fn title(&self) -> (String, String) {
        let u = &self.ask.from;
        let host = u.host_str().filter(|_| matches!(u.scheme(), "http" | "https")).map(|h| u.port().map_or(h.to_string(), |p| format!("{h}:{p}")));
        match (host, self.ask.framed) {
            (Some(h), false) => (h, " says".into()),
            (Some(h), true) => (h, " says, in a part of the page".into()),
            (None, false) => (String::new(), "This page says".into()),
            (None, true) => (String::new(), "A part of this page says".into()),
        }
    }
}

/// Where everything is.
struct Laid {
    panel: Rect,
    message: Rect,
    /// How many lines of the message show.
    rows: usize,
    field: Option<Rect>,
    stop: Option<Rect>,
    ok: Rect,
    cancel: Option<Rect>,
}

impl Laid {
    fn part(&self, p: (f32, f32)) -> Option<Part> {
        let all = [(Part::Field, self.field), (Part::Stop, self.stop), (Part::Ok, Some(self.ok)), (Part::Cancel, self.cancel)];
        all.into_iter().find(|(_, r)| r.is_some_and(|r| on(r, p))).map(|a| a.0)
    }
}

fn on(r: Rect, p: (f32, f32)) -> bool {
    p.0 >= r.0 && p.0 < r.2 && p.1 >= r.1 && p.1 < r.3
}

/// Break a text into lines of no more than this width: between words, or within one that is wider.
/// `measure` says how wide a piece is.
fn broken(text: &str, room: f32, mut measure: impl FnMut(&str) -> f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let para = para.replace('\t', "    ");
        let (mut line, mut w) = (String::new(), 0.0);
        for word in para.split_inclusive(' ') {
            // The space after a word may hang over the edge.
            if w + measure(word.trim_end()) <= room {
                w += measure(word);
                line.push_str(word);
                continue;
            }
            if !line.trim().is_empty() {
                out.push(std::mem::take(&mut line));
                w = 0.0;
            }
            if w + measure(word.trim_end()) > room {
                for ch in word.chars() {
                    let cw = measure(ch.encode_utf8(&mut [0; 4]));
                    if w + cw > room && !line.is_empty() && ch != ' ' {
                        out.push(std::mem::take(&mut line));
                        w = 0.0;
                    }
                    line.push(ch);
                    w += cw;
                }
            } else {
                w += measure(word);
                line.push_str(word);
            }
        }
        out.push(line);
    }
    out
}

impl App {
    fn dialog(&mut self) -> Option<&mut Dialog> {
        self.tabs[self.active].dialog.as_deref_mut()
    }

    /// The page of a tab has something to ask. Not to take it up is to let the page go.
    pub(super) fn page_says(&mut self, i: usize, ask: Ask) {
        let tab = &mut self.tabs[i];
        // It is of a page that is being left.
        if ask.load != tab.load_id {
            return;
        }
        // The page asks before it is all there: what shows still is the one before it, which did not ask.
        if tab.loading.is_some() {
            tab.frame = None;
        }
        tab.link = None;
        tab.dialog = Some(Box::new(Dialog::new(ask)));
        // It has the keyboard, unless that is in the address.
        if let Some(b) = &mut tab.find {
            b.focus = false;
        }
        self.dev_leave(i);
        if i == self.active {
            (self.status, self.spot_at) = (None, None);
            self.close_menu();
            self.steady();
            if let Some(w) = &self.window {
                w.set_cursor(CursorIcon::Default);
            }
        }
        self.redraw();
    }

    pub(super) fn dialog_answer(&mut self, yes: bool) {
        let Some(d) = self.tab().dialog.take() else { return };
        let _ = d.ask.answer.send(Answer { yes, text: d.text, stop: d.stop });
        self.redraw();
    }

    /// The dialog has the keyboard: nothing else in the window does.
    fn dialog_keys(&self) -> bool {
        let tab = &self.tabs[self.active];
        tab.dialog.is_some() && !self.editing && !self.finding() && !self.dev_focused() && self.asking.is_none() && self.places.pops.is_empty() && self.places.bubble.is_none()
    }

    /// The field of a dialog has the keyboard.
    pub(super) fn dialog_typing(&self) -> Option<bool> {
        self.tabs[self.active].dialog.as_ref().filter(|d| d.at == Part::Field && self.dialog_keys()).map(|d| d.line.picked())
    }

    /// Cut, copy, paste or select all in the field of a dialog. Answers whether that has the keyboard.
    pub(super) fn dialog_edit(&mut self, what: Edit) -> bool {
        if self.dialog_typing().is_none() {
            return false;
        }
        if let Some(d) = self.tabs[self.active].dialog.as_deref_mut() {
            d.line.edit(&mut d.text, what, &mut self.clip);
        }
        true
    }

    /// Lay the dialog out: in the middle under the toolbar, as high as it needs to be. Where there
    /// is not the room it covers what is above the page rather than lose its buttons.
    fn dialog_laid(&mut self) -> Option<Laid> {
        let s = self.scale;
        let w = (W * s).min(self.canvas.w as f32 - 16.0 * s);
        let (top, bottom) = (self.chrome() + 8.0 * s, self.canvas.h as f32 - 8.0 * s);
        let (font, fonts) = (self.ui_font, &mut self.fonts);
        let d = self.tabs[self.active].dialog.as_deref_mut()?;
        if d.made != (w, s) {
            d.lines = if d.ask.message.is_empty() { Vec::new() } else { broken(&d.ask.message, w - 2.0 * PAD * s - 8.0 * s, |t| fonts.measure(font, 13.5 * s, t)) };
            d.made = (w, s);
        }
        let (field, stop) = (d.ask.kind == Kind::Prompt, d.ask.stops);
        // All that is not the message: the title, the field, the offer to stop, and the buttons.
        let rest = (44.0 + if field { 42.0 } else { 0.0 } + if stop { 30.0 } else { 0.0 } + 62.0) * s;
        let room = ((bottom - top - rest) / (ROW * s)).floor().max(2.0) as usize;
        let rows = d.lines.len().min(MOST).min(room);
        d.top = d.top.min(d.lines.len() - rows);
        let h = rest + rows as f32 * ROW * s;
        let y0 = top.min(bottom - h).max(0.0).round();
        let x0 = ((self.canvas.w as f32 - w) / 2.0).round();
        let (x1, l, r) = (x0 + w, x0 + PAD * s, x0 + w - PAD * s);
        let message = (l, y0 + 44.0 * s, r, y0 + 44.0 * s + rows as f32 * ROW * s);
        let mut y = message.3;
        let field = field.then(|| {
            y += 42.0 * s;
            (l, y - 34.0 * s, r, y - 2.0 * s)
        });
        let stop = stop.then(|| {
            y += 30.0 * s;
            (l, y - 22.0 * s, r, y)
        });
        let (b, bw) = (y + 14.0 * s, 92.0 * s);
        let ok = (r - bw, b, r, b + 32.0 * s);
        let cancel = (d.ask.kind != Kind::Alert).then(|| (ok.0 - 10.0 * s - bw, b, ok.0 - 10.0 * s, ok.3));
        Some(Laid { panel: (x0, y0, x1, y0 + h), message, rows, field, stop, ok, cancel })
    }

    /// The place in the field's text that is nearest the pointer.
    fn dialog_index(&mut self, field: Rect) -> usize {
        let (s, font, x) = (self.scale, self.ui_font, self.cursor.0);
        let fonts = &mut self.fonts;
        let Some(d) = self.tabs[self.active].dialog.as_deref() else { return 0 };
        index_at(fonts, font, 13.5 * s, &d.text, &d.line, field.2 - field.0 - 20.0 * s, x - field.0 - 10.0 * s)
    }

    fn dialog_scroll(&mut self, by: i32, rows: usize) {
        if let Some(d) = self.dialog() {
            d.top = d.top.saturating_add_signed(by as isize).min(d.lines.len().saturating_sub(rows));
        }
        self.redraw();
    }

    /// Something other than a key happened. Answers whether it was for the dialog, or for the page that waits.
    pub(super) fn dialog_event(&mut self, event: &WindowEvent) -> bool {
        if self.tabs[self.active].dialog.is_none() || self.menu.is_some() || self.asking.is_some() {
            return false;
        }
        let at = match event {
            WindowEvent::CursorMoved { position, .. } => (position.x as f32, position.y as f32),
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => self.cursor,
            _ => return false,
        };
        let Some(laid) = self.dialog_laid() else { return false };
        // The lists and the bubble of the places lie over it.
        let over = on(laid.panel, at) && !matches!(self.places_at(at.0, at.1), Some(bar::At::Pop(..) | bar::At::Bubble(_) | bar::At::Offer(_)));
        let page = over || self.hit(at.0, at.1) == Hit::Page && at.1 < self.canvas.h as f32 - self.dev_h() && !self.on_find(at.0, at.1);
        let part = laid.part(at).filter(|_| over);
        match event {
            WindowEvent::CursorMoved { .. } => {
                if let Some(field) = laid.field.filter(|_| self.dialog().is_some_and(|d| d.line.dragging)) {
                    self.cursor = at;
                    let to = self.dialog_index(field);
                    if let Some(d) = self.dialog() {
                        d.line.caret = to;
                    }
                    self.redraw();
                    return true;
                }
                if let Some(d) = self.dialog().filter(|d| d.hover != part) {
                    d.hover = part;
                    self.redraw();
                }
                if !page {
                    return false;
                }
                self.cursor = at;
                if self.hover != Hit::None || self.status.is_some() {
                    (self.hover, self.status) = (Hit::None, None);
                    self.redraw();
                }
                if let Some(w) = &self.window {
                    w.set_cursor(if part == Some(Part::Field) { CursorIcon::Text } else { CursorIcon::Default });
                }
                true
            }
            // What was begun on the page before it asked is brought to its end there.
            WindowEvent::MouseInput { state: ElementState::Released, .. } => self.dialog().is_some_and(|d| std::mem::take(&mut d.line.dragging)) || page && !self.pressing,
            WindowEvent::MouseInput { button: MouseButton::Back | MouseButton::Forward, .. } => false,
            WindowEvent::MouseInput { button, .. } => {
                if page {
                    self.alt_alone = false;
                    if self.editing {
                        self.sync_address();
                    }
                    self.dev_leave(self.active);
                    if let Some(b) = &mut self.tab().find {
                        b.focus = false;
                    }
                    self.steady();
                    self.dialog_press(*button, part, laid.field);
                    self.redraw();
                }
                page
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if over {
                    let by = match delta {
                        MouseScrollDelta::LineDelta(_, y) => -y * 3.0,
                        MouseScrollDelta::PixelDelta(p) => -p.y as f32 / (ROW * self.scale),
                    };
                    self.dialog_scroll(if by < 0.0 { by.floor() } else { by.ceil() } as i32, laid.rows);
                }
                page
            }
            _ => false,
        }
    }

    fn dialog_press(&mut self, button: MouseButton, part: Option<Part>, field: Option<Rect>) {
        let Some(d) = self.dialog() else { return };
        let ready = d.ready();
        match (button, part) {
            (MouseButton::Left, Some(Part::Ok)) if ready => self.dialog_answer(true),
            (MouseButton::Left, Some(Part::Cancel)) => self.dialog_answer(false),
            (MouseButton::Left, Some(Part::Stop)) => (d.at, d.stop) = (Part::Stop, !d.stop),
            (MouseButton::Left, Some(Part::Field)) => {
                d.at = Part::Field;
                let at = field.map_or(0, |f| self.dialog_index(f));
                let (now, (x, y)) = (std::time::Instant::now(), self.cursor);
                let again = self.last_press.filter(|(t, p, _)| now - *t < std::time::Duration::from_millis(500) && (p.0 - x).abs() < 4.0 && (p.1 - y).abs() < 4.0);
                let clicks = again.map_or(1, |p| p.2 + 1);
                self.last_press = Some((now, (x, y), clicks));
                let extend = self.mods.shift_key();
                let Some(d) = self.dialog() else { return };
                match clicks {
                    1 => {
                        d.line.caret = at;
                        if !extend {
                            d.line.anchor = at;
                        }
                        d.line.dragging = true;
                    }
                    2 => d.line.word_at(&d.text, at),
                    _ => d.line.all(&d.text),
                }
            }
            (MouseButton::Right, Some(Part::Field)) => {
                d.at = Part::Field;
                self.spot = Default::default();
                self.open_at(menu::line_context(), self.cursor, false);
            }
            _ => {}
        }
    }

    /// A key went down, which types `text`, or came up. Answers whether it was for the dialog, or for the page that waits.
    pub(super) fn dialog_key(&mut self, key: &Key, text: Option<&str>, pressed: bool, repeat: bool) -> bool {
        if self.menu.is_some() || !self.dialog_keys() {
            return false;
        }
        let (ctrl, alt, shift) = (self.mods.control_key() || self.mods.super_key(), self.mods.alt_key(), self.mods.shift_key());
        if matches!(key, Key::Named(NamedKey::Alt)) {
            // It opens the menus, which the page does not hear of.
            if pressed { let _ = self.menu_key(key, repeat); } else { self.alt_released() }
            return true;
        }
        // What is the window's stays the window's.
        let window = match key {
            Key::Named(NamedKey::F1 | NamedKey::F5 | NamedKey::F10 | NamedKey::F12) => true,
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) if alt && !ctrl => true,
            Key::Character(c) if alt && !ctrl => menu::lettered(c).is_some(),
            Key::Named(NamedKey::Tab) if ctrl => true,
            Key::Named(NamedKey::Delete) => ctrl && shift,
            Key::Character(c) if ctrl && !alt => {
                let c = c.to_lowercase();
                "dhjlnoqrtw".contains(&c) || shift && "bcipt".contains(&c)
            }
            _ => false,
        };
        if window {
            return false;
        }
        if !pressed {
            return true;
        }
        self.alt_alone = false;
        let Some(laid) = self.dialog_laid() else { return false };
        let Some(d) = self.dialog() else { return false };
        let (at, ready, parts) = (d.at, d.ready(), d.parts());
        let here = parts.iter().position(|p| *p == at).unwrap_or(0);
        let page = laid.rows as i32 - 1;
        match key {
            Key::Named(NamedKey::Escape) if !repeat => self.dialog_answer(false),
            Key::Named(NamedKey::Enter) if at == Part::Cancel && !repeat => self.dialog_answer(false),
            Key::Named(NamedKey::Enter) if ready && !repeat => self.dialog_answer(true),
            Key::Named(NamedKey::Tab) => d.at = parts[(here + if shift { parts.len() - 1 } else { 1 }) % parts.len()],
            Key::Named(NamedKey::ArrowUp) => self.dialog_scroll(-1, laid.rows),
            Key::Named(NamedKey::ArrowDown) => self.dialog_scroll(1, laid.rows),
            Key::Named(NamedKey::PageUp) => self.dialog_scroll(-page, laid.rows),
            Key::Named(NamedKey::PageDown) => self.dialog_scroll(page, laid.rows),
            _ if at == Part::Field => {
                if let Key::Character(c) = key && ctrl && !alt && !shift && let Some(what) = Edit::of(c) {
                    self.dialog_edit(what);
                } else {
                    // AltGr, which types, is told of as both of these.
                    d.line.key(&mut d.text, key, text, ctrl && !(alt && text.is_some()), shift);
                }
            }
            Key::Named(NamedKey::Home) => self.dialog_scroll(i32::MIN + 1, laid.rows),
            Key::Named(NamedKey::End) => self.dialog_scroll(i32::MAX, laid.rows),
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) if at == Part::Ok && d.ask.kind != Kind::Alert => d.at = Part::Cancel,
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) if at == Part::Cancel => d.at = Part::Ok,
            Key::Named(NamedKey::Space) if !repeat => match at {
                Part::Stop => d.stop = !d.stop,
                Part::Cancel => self.dialog_answer(false),
                _ if ready => self.dialog_answer(true),
                _ => {}
            },
            _ => {}
        }
        self.redraw();
        true
    }

    /// The sign in the tab strip that a tab has something to ask: a dot at the corner of its badge.
    pub(super) fn dialog_mark(&mut self, i: usize, x: f32, y: f32) {
        if i != self.active && self.tabs[i].dialog.is_some() {
            let s = self.scale;
            self.canvas.fill_circle(x + 7.0 * s, y - 7.0 * s, 5.5 * s, INK);
            self.canvas.fill_circle(x + 7.0 * s, y - 7.0 * s, 4.0 * s, EMBER);
        }
    }

    pub(super) fn dialog_draw(&mut self) {
        // While the window asks something itself, this waits.
        if self.asking.is_some() {
            return;
        }
        let Some(laid) = self.dialog_laid() else { return };
        let (s, top, end) = (self.scale, self.chrome(), self.canvas.h as f32 - self.dev_h());
        let keys = self.dialog_keys();
        let (font, bold) = (self.ui_font, self.ui_bold);
        // The page has no caret while it waits.
        if let Some(c) = self.caret.take() {
            c.show(&mut self.canvas, false);
        }
        let Some(d) = self.tabs[self.active].dialog.as_deref_mut() else { return };
        d.since.get_or_insert_with(std::time::Instant::now);
        let (c, fonts) = (&mut self.canvas, &mut self.fonts);
        c.fill_rect(0.0, top, c.w as f32, end, Color { a: 56, ..INK });
        let p = laid.panel;
        for k in 0..6 {
            let k = k as f32 * s;
            c.fill_rect(p.0 - k, p.1 - k + 3.0 * s, p.2 + k, p.3 + k + 3.0 * s, Color { r: 0, g: 0, b: 0, a: 9 });
        }
        rrect(c, p.0 - 1.0, p.1 - 1.0, p.2 + 1.0, p.3 + 1.0, 10.0 * s, FAINT);
        rrect(c, p.0, p.1, p.2, p.3, 9.0 * s, Color::WHITE);
        let (x, x1) = (laid.message.0, laid.message.2);

        // Of a name that is too long the end shows: whose it is stands there.
        let (host, says) = d.title();
        let (hw, sw, base) = (fonts.measure(bold, 14.5 * s, &host), fonts.measure(bold, 14.5 * s, &says), p.1 + 29.0 * s);
        let room = (x1 - x - sw).max(0.0);
        let old = c.set_clip(x, p.1, x + room.min(hw), p.3);
        c.text(fonts, bold, 14.5 * s, x - (hw - room).max(0.0), base, &host, TEXT, 0.0);
        c.restore_clip(old);
        c.text(fonts, bold, 14.5 * s, x + room.min(hw), base, &says, TEXT, 0.0);

        let old = c.set_clip(x, laid.message.1, x1, laid.message.3);
        for (i, text) in d.lines.iter().skip(d.top).take(laid.rows).enumerate() {
            c.text(fonts, font, 13.5 * s, x, laid.message.1 + (i as f32 + 0.72) * ROW * s, text, TEXT, 0.0);
        }
        c.restore_clip(old);
        if d.lines.len() > laid.rows {
            let (h, all) = (laid.message.3 - laid.message.1, d.lines.len() as f32);
            let th = (h * laid.rows as f32 / all).max(20.0 * s);
            let y = laid.message.1 + (h - th) * d.top as f32 / (all - laid.rows as f32);
            rrect(c, x1 + 3.0 * s, y, x1 + 8.0 * s, y + th, 2.5 * s, MUTED);
        }

        if let Some(f) = laid.field {
            let focus = keys && d.at == Part::Field;
            rrect(c, f.0 - 1.5 * s, f.1 - 1.5 * s, f.2 + 1.5 * s, f.3 + 1.5 * s, 7.5 * s, if focus { EMBER } else { RULE });
            rrect(c, f.0, f.1, f.2, f.3, 6.0 * s, Color::WHITE);
            let (tx, base, size_px) = (f.0 + 10.0 * s, (f.1 + f.3) / 2.0 + 13.5 * s * 0.36, 13.5 * s);
            let old = c.set_clip(f.0 + 6.0 * s, f.1, f.2 - 6.0 * s, f.3);
            if focus {
                draw_line(c, fonts, font, size_px, (tx, base, f.1 + 6.0 * s, f.3 - 6.0 * s, f.2 - f.0 - 20.0 * s), s, &d.text, &d.line, None);
            } else {
                c.text(fonts, font, size_px, tx, base, &d.text, TEXT, 0.0);
            }
            c.restore_clip(old);
        }
        if let Some(r) = laid.stop {
            let (bx, by, b) = (r.0, (r.1 + r.3) / 2.0 - 7.5 * s, 15.0 * s);
            let ring = if keys && d.at == Part::Stop { EMBER } else if d.hover == Some(Part::Stop) { TEXT } else { MUTED };
            rrect(c, bx, by, bx + b, by + b, 4.0 * s, ring);
            rrect(c, bx + 1.5 * s, by + 1.5 * s, bx + b - 1.5 * s, by + b - 1.5 * s, 2.5 * s, if d.stop { INK } else { Color::WHITE });
            if d.stop {
                line(c, (bx + 4.0 * s, by + 7.5 * s), (bx + 6.5 * s, by + 10.2 * s), 1.6 * s, Color::WHITE);
                line(c, (bx + 6.5 * s, by + 10.2 * s), (bx + 11.0 * s, by + 4.8 * s), 1.6 * s, Color::WHITE);
            }
            c.text(fonts, font, 12.5 * s, bx + b + 8.0 * s, by + 12.0 * s, "Let this page show no more of these", TEXT, 0.0);
        }
        for (r, label, part) in [(Some(laid.ok), "OK", Part::Ok), (laid.cancel, "Cancel", Part::Cancel)] {
            let Some(r) = r else { continue };
            let (hot, main) = (d.hover == Some(part), part == Part::Ok);
            if keys && d.at == part {
                rrect(c, r.0 - 3.5 * s, r.1 - 3.5 * s, r.2 + 3.5 * s, r.3 + 3.5 * s, 10.5 * s, EMBER);
                rrect(c, r.0 - 1.5 * s, r.1 - 1.5 * s, r.2 + 1.5 * s, r.3 + 1.5 * s, 8.5 * s, Color::WHITE);
            }
            rrect(c, r.0, r.1, r.2, r.3, 7.0 * s, if main { if hot { INK_HOVER } else { INK } } else if hot { PAPER_HOVER } else { FIELD });
            let w = fonts.measure(bold, 12.5 * s, label);
            c.text(fonts, bold, 12.5 * s, (r.0 + r.2 - w) / 2.0, (r.1 + r.3) / 2.0 + 4.5 * s, label, if main { Color::WHITE } else { TEXT }, 0.0);
        }
    }
}

#[cfg(test)]
impl Dialog {
    /// It has been on show for a while; or only just came.
    pub fn read(&mut self) {
        self.since = Some(std::time::Instant::now() - SOON);
    }

    pub fn fresh(&mut self) {
        self.since = Some(std::time::Instant::now());
    }

    pub fn offers(&self) -> bool {
        self.ask.stops
    }

    pub fn asked(&self) -> (Kind, String) {
        (self.ask.kind, self.ask.message.clone())
    }

    pub fn who(&self) -> String {
        let (host, says) = self.title();
        host + &says
    }

    /// The first line that shows of the message, and the last there is.
    pub fn first(&self) -> String {
        self.lines[self.top].clone()
    }

    pub fn last(&self) -> String {
        self.lines.last().cloned().unwrap_or_default()
    }
}

#[cfg(test)]
impl App {
    /// The middle of OK, and of Cancel where there is one.
    pub(super) fn dialog_buttons(&mut self) -> [(f32, f32); 2] {
        let laid = self.dialog_laid().unwrap();
        [laid.ok, laid.cancel.unwrap_or(laid.ok)].map(|r| ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_broken_between_words_or_within_long_ones() {
        let lines = |t: &str| broken(t, 10.0, |s| s.chars().count() as f32);
        assert_eq!(lines("one two three four"), ["one two ", "three four"]);
        assert_eq!(lines("a\n\n  b"), ["a", "", "  b"], "the page's own lines and spaces are kept");
        assert_eq!(lines("to abcdefghijklmno on"), ["to ", "abcdefghij", "klmno on"]);
        assert_eq!(lines("abcdefghij klm"), ["abcdefghij ", "klm"]);
    }
}
