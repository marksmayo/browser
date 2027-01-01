//! The address field as a line that is edited, and the places offered under it.
//!
//! A line of the window's own (the address, a name in the bookmark bubble) has a caret and may
//! have a selection: the arrows move the caret, by words with Ctrl and to the ends with Home and
//! End; Shift makes them select; what is typed, pasted or cut goes where the caret is, and can be
//! undone.
//!
//! While an address is typed, the places it might mean are listed under the field: what Enter
//! would do with the text as it stands (which may begin with the keyword of a bookmark: see
//! `places::store::Store::keyed`), the open tabs and the places gone to before whose names
//! or addresses have words beginning with what was typed (the likeliest first: see
//! `places::store::Store::offers`), and a search of the web for it. The arrows and Tab go through
//! them, Enter goes to the one in hand, Shift+Delete forgets it, and Escape puts the list away.

use super::*;
use crate::places::How;

/// A line of text being edited: where the caret is, and where the selection began.
#[derive(Default, Clone)]
pub(super) struct Line {
    /// Both count bytes, and are always between two characters.
    pub caret: usize,
    pub anchor: usize,
    undo: Vec<(String, usize, usize)>,
    redo: Vec<(String, usize, usize)>,
    /// The text and whether it was all selected, as the line last left them: what differs was changed from outside.
    seen: String,
    was_all: bool,
    /// The button went down in the line and is still down: the pointer selects.
    pub dragging: bool,
    /// What an input method is putting together at the caret, which is no part of the text yet.
    pub preedit: Option<crate::ime::Preedit>,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Line {
    pub fn range(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn picked(&self) -> bool {
        self.caret != self.anchor
    }

    pub fn all(&mut self, text: &str) {
        (self.anchor, self.caret) = (0, text.len());
    }

    pub fn to_end(&mut self, text: &str) {
        (self.anchor, self.caret) = (text.len(), text.len());
    }

    /// Take in what was done to the text, or to its being selected whole, by other means than this line's.
    pub fn sync(&mut self, text: &str, selected: bool) {
        if text != self.seen {
            self.undo.clear();
            self.redo.clear();
            self.to_end(text);
            self.was_all = false;
        }
        if selected != self.was_all || self.caret > text.len() || self.anchor > text.len() || !text.is_char_boundary(self.caret) || !text.is_char_boundary(self.anchor) {
            if selected { self.all(text) } else { self.to_end(text) }
        }
        self.leave(text);
    }

    /// Remember how the line is left. Answers whether all of it is selected.
    pub fn leave(&mut self, text: &str) -> bool {
        if self.seen != text {
            self.seen = text.to_string();
        }
        self.was_all = !text.is_empty() && self.range() == (0, text.len());
        self.was_all
    }

    fn note(&mut self, text: &str) {
        self.undo.push((text.to_string(), self.caret, self.anchor));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Put text where the caret is, in place of what is selected.
    pub fn insert(&mut self, text: &mut String, new: &str) {
        self.note(text);
        let (a, b) = self.range();
        text.replace_range(a..b, new);
        (self.caret, self.anchor) = (a + new.len(), a + new.len());
    }

    /// Where the caret would be one step on: a character, or a word.
    fn next(&self, text: &str, back: bool, word: bool) -> usize {
        let at = self.caret;
        if back {
            let mut before = text[..at].char_indices().rev().peekable();
            if !word {
                return before.next().map_or(0, |(i, _)| i);
            }
            let mut to = at;
            while let Some(&(i, c)) = before.peek().filter(|(_, c)| !is_word(*c)) {
                (to, _) = (i, c);
                before.next();
            }
            while let Some(&(i, _)) = before.peek().filter(|(_, c)| is_word(*c)) {
                to = i;
                before.next();
            }
            to
        } else {
            let mut after = text[at..].char_indices().peekable();
            if !word {
                return after.next().map_or(at, |(_, c)| at + c.len_utf8());
            }
            let mut to = at;
            while let Some(&(i, c)) = after.peek().filter(|(_, c)| !is_word(*c)) {
                to = at + i + c.len_utf8();
                after.next();
            }
            while let Some(&(i, c)) = after.peek().filter(|(_, c)| is_word(*c)) {
                to = at + i + c.len_utf8();
                after.next();
            }
            to
        }
    }

    /// Move the caret a step; with `extend` the selection grows or shrinks with it. Without, a
    /// selection is let go of at the end the step heads for.
    pub fn step(&mut self, text: &str, back: bool, word: bool, extend: bool) {
        if !extend && self.picked() && !word {
            let (a, b) = self.range();
            self.caret = if back { a } else { b };
        } else {
            self.caret = self.next(text, back, word);
        }
        if !extend {
            self.anchor = self.caret;
        }
    }

    pub fn edge(&mut self, text: &str, start: bool, extend: bool) {
        self.caret = if start { 0 } else { text.len() };
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// Take out what is selected, or failing that the character (or word) before or after the caret.
    pub fn erase(&mut self, text: &mut String, back: bool, word: bool) -> bool {
        if !self.picked() {
            self.anchor = self.next(text, back, word);
        }
        if !self.picked() {
            return false;
        }
        self.insert(text, "");
        true
    }

    /// Select the word at a place.
    pub fn word_at(&mut self, text: &str, at: usize) {
        let at = at.min(text.len());
        let kind = |c: char| is_word(c);
        let here = text[at..].chars().next().or_else(|| text[..at].chars().next_back()).map(kind);
        let Some(here) = here else { return };
        let start = text[..at].char_indices().rev().take_while(|(_, c)| kind(*c) == here).last().map_or(at, |(i, _)| i);
        let end = text[at..].char_indices().take_while(|(_, c)| kind(*c) == here).last().map_or(at, |(i, c)| at + i + c.len_utf8());
        (self.anchor, self.caret) = (start, end);
    }

    pub fn undo(&mut self, text: &mut String, back: bool) -> bool {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some((was, caret, anchor)) = from.pop() else { return false };
        to.push((std::mem::replace(text, was), self.caret, self.anchor));
        (self.caret, self.anchor) = (caret, anchor);
        true
    }

    /// Cut, copy, paste or select all. Answers whether the text changed.
    pub fn edit(&mut self, text: &mut String, what: Edit, clip: &mut String) -> bool {
        let (a, b) = self.range();
        match what {
            Edit::SelectAll => self.all(text),
            Edit::Copy | Edit::Cut => {
                if a == b {
                    return false;
                }
                crate::interact::copy(clip, &text[a..b]);
                if what == Edit::Cut {
                    self.insert(text, "");
                    return true;
                }
            }
            Edit::Paste => {
                let got: String = crate::interact::paste(clip).chars().filter(|c| !c.is_control()).collect();
                if !got.trim().is_empty() {
                    self.insert(text, got.trim());
                    return true;
                }
            }
        }
        false
    }

    /// A key went down in the line. `None` if it is not one of the line's; otherwise whether the text changed.
    pub fn key(&mut self, text: &mut String, key: &Key, typed: Option<&str>, ctrl: bool, shift: bool) -> Option<bool> {
        match key {
            Key::Named(NamedKey::ArrowLeft) => self.step(text, true, ctrl, shift),
            Key::Named(NamedKey::ArrowRight) => self.step(text, false, ctrl, shift),
            Key::Named(NamedKey::Home) => self.edge(text, true, shift),
            Key::Named(NamedKey::End) => self.edge(text, false, shift),
            Key::Named(NamedKey::Backspace) => return Some(self.erase(text, true, ctrl)),
            Key::Named(NamedKey::Delete) if !shift => return Some(self.erase(text, false, ctrl)),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("z") => return Some(self.undo(text, !shift)),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("y") => return Some(self.undo(text, false)),
            _ if !ctrl => {
                let typed: String = typed.unwrap_or_default().chars().filter(|c| !c.is_control()).collect();
                if typed.is_empty() {
                    return None;
                }
                self.insert(text, &typed);
                return Some(true);
            }
            _ => return None,
        }
        Some(false)
    }
}

/// How far the text of a line is moved to the left so that its caret shows in the room there is.
fn slide(fonts: &mut Fonts, font: usize, size_px: f32, text: &str, caret: usize, room: f32) -> f32 {
    (fonts.measure(font, size_px, &text[..caret.min(text.len())]) - room + size_px).max(0.0)
}

/// The place in a line's text nearest a point `x` from where the text begins.
pub(super) fn index_at(fonts: &mut Fonts, font: usize, size_px: f32, text: &str, line: &Line, room: f32, x: f32) -> usize {
    let x = x + slide(fonts, font, size_px, text, line.caret, room);
    let mut last = 0.0;
    for (i, c) in text.char_indices() {
        let w = fonts.measure(font, size_px, &text[..i + c.len_utf8()]);
        if x < (last + w) / 2.0 {
            return i;
        }
        last = w;
    }
    text.len()
}

/// Draw a line being edited: its selection, its text, what is offered to finish it, and the caret.
/// The text begins at `x` and has `room` to show in; `top` and `bottom` bound the selection and the caret.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_line(c: &mut Canvas, fonts: &mut Fonts, font: usize, size_px: f32, (x, base, top, bottom, room): (f32, f32, f32, f32, f32), s: f32, text: &str, line: &Line, hint: Option<&str>) {
    let pre = line.preedit.as_ref().map(|p| {
        // It shows in place of what is selected.
        let (a, b) = (line.range().0.min(text.len()), line.range().1.min(text.len()));
        (format!("{}{}{}", &text[..a], p.text, &text[b..]), a, p)
    });
    let (text, at) = pre.as_ref().map_or((text, None), |(t, a, p)| (t.as_str(), Some(a + p.caret())));
    let line = &Line { caret: at.unwrap_or(line.caret), anchor: at.unwrap_or(line.anchor), ..Line::default() };
    let caret = line.caret.min(text.len());
    let (a, b) = (line.anchor.min(text.len()).min(caret), line.anchor.min(text.len()).max(caret));
    let x = x - slide(fonts, font, size_px, text, caret, room);
    let at = |fonts: &mut Fonts, i: usize| x + fonts.measure(font, size_px, &text[..i]);
    if a != b {
        let (x0, x1) = (at(fonts, a), at(fonts, b));
        c.fill_rect(x0 - 1.0 * s, top, x1 + 1.0 * s, bottom, EMBER_TINT);
    }
    let width = fonts.measure(font, size_px, text);
    if let Some(rest) = hint.filter(|_| a == b && caret == text.len()) {
        let more = fonts.measure(font, size_px, rest);
        c.fill_rect(x + width + 3.0 * s, top, x + width + more + 5.0 * s, bottom, EMBER_TINT);
        c.text(fonts, font, size_px, x + width + 3.0 * s, base, rest, MUTED, 0.0);
    }
    c.text(fonts, font, size_px, x, base, text, TEXT, 0.0);
    let mut spot = caret;
    if let Some((_, from, p)) = &pre {
        let mut under = |a: usize, b: usize, thick: f32| {
            let (x0, x1) = (at(fonts, from + a), at(fonts, from + b));
            c.fill_rect(x0, bottom - thick, x1, bottom, TEXT);
        };
        under(0, p.text.len(), s.max(1.0));
        if let Some((a, b)) = p.part.filter(|p| p.0 != p.1) {
            under(a, b, 2.0 * s.max(1.0));
            spot = from + a;
        }
    }
    let sx = at(fonts, spot);
    crate::ime::at(c, (sx, top, sx + 1.0, bottom));
    if a == b && pre.as_ref().is_none_or(|(.., p)| p.part.is_some()) {
        let cx = at(fonts, caret);
        crate::caret::draw(c, (cx + 1.0, top + 1.0 * s, cx + 1.0 + (1.5 * s).max(1.0), bottom - 1.0 * s), EMBER);
    }
}

/// One of the places offered under the address field.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    /// Go to what was typed, as an address.
    Go,
    /// Look for what was typed on the web.
    Search,
    /// A place gone to before, or a bookmark.
    Place,
    /// A bookmark whose keyword was typed, with the words after it filled in.
    Keyword,
    /// A tab that is open: go to it rather than open the page again.
    Tab(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Offered {
    pub kind: Kind,
    pub url: String,
    pub title: String,
    pub marked: bool,
}

/// The list under the address field.
#[derive(Default)]
pub(super) struct Offers {
    pub rows: Vec<Offered>,
    /// The row in hand, once the arrows have been there.
    pub at: Option<usize>,
    /// What was typed, which the row in hand has taken the place of in the field.
    pub typed: String,
}

const ROW: f32 = 34.0;

/// Is what was typed looked for on the web rather than gone to? (As `App::submit_address` decides.)
pub(super) fn is_search(text: &str) -> bool {
    text.contains(' ') || (!text.contains('.') && !text.contains(':') && !text.contains('/'))
}

/// Where a search of the web for some words is.
pub(super) fn search_url(text: &str) -> Url {
    let q: String = url::form_urlencoded::byte_serialize(text.trim().as_bytes()).collect();
    Url::parse(&format!("https://html.duckduckgo.com/html/?q={q}")).unwrap()
}

impl App {
    /// Take in what the rest of the window did to the address since the line last saw it.
    fn line_sync(&mut self) {
        self.places.line.sync(&self.address, self.selected);
    }

    /// Is any of the address selected?
    pub(super) fn address_picked(&self) -> bool {
        let mut line = self.places.line.clone();
        line.sync(&self.address, self.selected);
        line.picked()
    }

    fn line_left(&mut self) {
        self.selected = self.places.line.leave(&self.address);
    }

    /// Where the text of the address begins, and how much room it has.
    fn address_room(&self) -> (f32, f32) {
        let (f, s) = (self.field(), self.scale);
        (f.0 + 34.0 * s, f.2 - 14.0 * s - (f.0 + 34.0 * s) - 8.0 * s)
    }

    /// Draw the address while it is edited (called with the field's clip set).
    pub(super) fn draw_address(c: &mut Canvas, fonts: &mut Fonts, font: usize, s: f32, f: (f32, f32, f32, f32), text: &str, line: &Line, selected: bool, hint: Option<&str>) {
        let size_px = 13.5 * s;
        let mut line = line.clone();
        line.sync(text, selected);
        let x = f.0 + 34.0 * s;
        draw_line(c, fonts, font, size_px, (x, (f.1 + f.3) / 2.0 + size_px * 0.36, f.1 + 5.0 * s, f.3 - 5.0 * s, f.2 - 14.0 * s - x - 8.0 * s), s, text, &line, hint);
    }

    /// Cut, copy, paste or select all in the address, at the caret.
    pub(super) fn address_edit(&mut self, what: Edit) {
        self.line_sync();
        let changed = self.places.line.edit(&mut self.address, what, &mut self.clip);
        self.line_left();
        self.hint = None;
        if changed {
            self.offer();
        }
    }

    /// The main button went down in the address field, already being edited: the caret goes
    /// there; twice selects the word, three times the line, and with Shift the selection reaches there.
    pub(super) fn address_press(&mut self, clicks: u32) {
        self.line_sync();
        let (x0, room) = self.address_room();
        let (font, size_px, x) = (self.ui_font, 13.5 * self.scale, self.cursor.0 - x0);
        let at = index_at(&mut self.fonts, font, size_px, &self.address, &self.places.line, room, x);
        let line = &mut self.places.line;
        match clicks {
            1 => {
                line.caret = at;
                if !self.mods.shift_key() {
                    line.anchor = at;
                }
                line.dragging = true;
            }
            2 => line.word_at(&self.address, at),
            _ => line.all(&self.address),
        }
        self.hint = None;
        self.line_left();
        self.redraw();
    }

    /// The pointer moved with the button held since it went down in the address: it selects.
    pub(super) fn address_drag(&mut self) {
        let (x0, room) = self.address_room();
        let (font, size_px, x) = (self.ui_font, 13.5 * self.scale, self.cursor.0 - x0);
        let at = index_at(&mut self.fonts, font, size_px, &self.address, &self.places.line, room, x);
        if at != self.places.line.caret {
            self.places.line.caret = at;
            self.line_left();
            self.redraw();
        }
    }

    /// Put the list of places away.
    pub(super) fn drop_close(&mut self) {
        if self.places.drop.take().is_some() {
            self.redraw();
        }
    }

    /// List the places that what is typed might mean.
    pub(super) fn offer(&mut self) {
        let typed = self.address.trim().to_string();
        if typed.is_empty() || !self.editing {
            return self.drop_close();
        }
        let mut rows = Vec::new();
        if let Some((title, url)) = crate::places::keyed(&typed) {
            rows.push(Offered { kind: Kind::Keyword, url, title, marked: true });
        }
        let search = Offered { kind: Kind::Search, url: search_url(&typed).to_string(), title: typed.clone(), marked: false };
        if is_search(&typed) {
            rows.push(search.clone());
        } else {
            rows.push(Offered { kind: Kind::Go, url: crate::to_url(&typed).to_string(), title: typed.clone(), marked: false });
        }
        // The tabs that are open, by the words of their names and addresses.
        let words: Vec<String> = typed.split_whitespace().map(str::to_lowercase).collect();
        for (i, tab) in self.tabs.iter().enumerate() {
            let Some(url) = tab.url.as_ref().filter(|u| i != self.active && u.as_str() != "about:blank") else { continue };
            let hay = format!("{} {}", tab.title.to_lowercase(), crate::places::store::bare(url.as_str()).to_lowercase());
            if words.iter().all(|w| crate::places::store::begins_word(&hay, w)) && rows.iter().filter(|r| matches!(r.kind, Kind::Tab(_))).count() < 3 {
                rows.push(Offered { kind: Kind::Tab(i), url: url.to_string(), title: tab.title.clone(), marked: tab.marked });
            }
        }
        for o in crate::places::offers(&typed, 6) {
            if !rows.iter().any(|r| r.url == o.url) {
                rows.push(Offered { kind: Kind::Place, url: o.url, title: o.title, marked: o.marked });
            }
        }
        if rows.iter().any(|r| r.kind == Kind::Go) {
            rows.push(search);
        }
        self.places.drop = Some(Offers { rows, at: None, typed: self.address.clone() });
        self.redraw();
    }

    /// Where the list is: its sides, its top, and the height of a row.
    pub(super) fn drop_box(&self) -> Option<(f32, f32, f32, f32)> {
        let n = self.places.drop.as_ref().filter(|_| self.editing)?.rows.len();
        let (f, s) = (self.field(), self.scale);
        Some((f.0, f.3 + 5.0 * s, f.2, f.3 + 5.0 * s + n as f32 * ROW * s + 8.0 * s))
    }

    pub(super) fn drop_at(&self, x: f32, y: f32) -> Option<usize> {
        let (x0, y0, x1, y1) = self.drop_box()?;
        if x < x0 || x >= x1 || y < y0 || y >= y1 {
            return None;
        }
        let n = self.places.drop.as_ref()?.rows.len();
        Some((((y - y0 - 4.0 * self.scale) / (ROW * self.scale)).max(0.0) as usize).min(n.saturating_sub(1)))
    }

    /// Go to one of the places offered.
    pub(super) fn drop_go(&mut self, i: usize) {
        let Some(row) = self.places.drop.as_ref().and_then(|d| d.rows.get(i).cloned()) else { return };
        self.places.drop = None;
        match row.kind {
            Kind::Tab(t) if t < self.tabs.len() => self.switch_tab(t),
            _ => {
                if let Ok(url) = Url::parse(&row.url) {
                    self.load(url, true);
                    self.places.how = Some((self.active, self.tabs[self.active].load_id, How::Typed));
                }
            }
        }
    }

    /// A key went down while the address is edited. `None` if the key is for the rest of the window.
    pub(super) fn address_key(&mut self, key: &Key, text: Option<&str>) -> Option<bool> {
        let ctrl = self.mods.control_key() || self.mods.super_key();
        let (shift, alt) = (self.mods.shift_key(), self.mods.alt_key());
        if alt {
            return None;
        }
        let n = self.places.drop.as_ref().map_or(0, |d| d.rows.len());
        let at = self.places.drop.as_ref().and_then(|d| d.at);
        match key {
            // Through the places offered: the field shows the one in hand.
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp | NamedKey::Tab) if !ctrl => {
                if n == 0 {
                    if matches!(key, Key::Named(NamedKey::ArrowDown)) {
                        self.offer();
                    }
                    return Some(false);
                }
                let back = matches!(key, Key::Named(NamedKey::ArrowUp)) || (shift && matches!(key, Key::Named(NamedKey::Tab)));
                let to = match (at, back) {
                    (None, false) => 0,
                    (None, true) => n - 1,
                    (Some(a), false) => (a + 1) % n,
                    (Some(a), true) => (a + n - 1) % n,
                };
                self.drop_pick(Some(to));
            }
            Key::Named(NamedKey::Enter) => {
                match at {
                    Some(i) => {
                        self.drop_go(i);
                        if !self.editing {
                            return Some(false);
                        }
                        self.editing = false;
                    }
                    None => {
                        self.places.drop = None;
                        let before = self.tabs[self.active].load_id;
                        match crate::places::keyed(&self.address).and_then(|k| Url::parse(&k.1).ok()) {
                            Some(url) => self.load(url, true),
                            None => self.submit_address(),
                        }
                        if self.tabs[self.active].load_id != before {
                            self.places.how = Some((self.active, self.tabs[self.active].load_id, How::Typed));
                        }
                    }
                }
            }
            // The first press of Escape gives back what was typed, if a place offered had taken its place.
            Key::Named(NamedKey::Escape) if at.is_some() => self.drop_pick(None),
            Key::Named(NamedKey::Escape) => {
                self.places.drop = None;
                return None;
            }
            // Forget the place in hand: it is not offered again.
            Key::Named(NamedKey::Delete) if shift => {
                let Some(row) = at.and_then(|i| self.places.drop.as_ref()?.rows.get(i).cloned()).filter(|r| r.kind == Kind::Place) else { return Some(false) };
                crate::places::forget_place(&row.url);
                let typed = self.places.drop.as_ref().map(|d| d.typed.clone()).unwrap_or_default();
                self.address = typed;
                self.offer();
                if let Some(d) = &mut self.places.drop {
                    d.at = at.filter(|&i| i < d.rows.len());
                }
                let at = self.places.drop.as_ref().and_then(|d| d.at);
                self.drop_pick(at);
            }
            _ => {
                self.line_sync();
                let was_hint = self.hint.is_some();
                // The first press of Backspace only turns down what was offered to finish the address.
                if was_hint && matches!(key, Key::Named(NamedKey::Backspace)) && !self.places.line.picked() {
                    self.hint = None;
                    self.redraw();
                    return Some(false);
                }
                let before = self.address.len();
                let changed = self.places.line.key(&mut self.address, key, text, ctrl, shift)?;
                self.line_left();
                self.hint = None;
                if changed {
                    // A place gone to before that begins so is offered: Enter takes it.
                    let line = &self.places.line;
                    if crate::places::keyed(&self.address).is_none() && self.address.len() > before && line.caret == self.address.len() && !line.picked() {
                        self.hint = crate::places::complete(&self.address).and_then(|whole| {
                            let bare = self.address.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
                            whole.strip_prefix(bare).filter(|rest| !rest.is_empty()).map(str::to_string)
                        });
                    }
                    self.offer();
                }
            }
        }
        self.redraw();
        Some(false)
    }

    /// Take a row of the list in hand: the field shows its address. With none, what was typed is back.
    fn drop_pick(&mut self, at: Option<usize>) {
        let Some(d) = &mut self.places.drop else { return };
        d.at = at;
        self.address = match at.and_then(|i| d.rows.get(i)) {
            Some(r) if matches!(r.kind, Kind::Place | Kind::Tab(_)) => r.url.clone(),
            _ => d.typed.clone(),
        };
        self.hint = None;
        self.selected = false;
        self.places.line.sync(&self.address, false);
        self.redraw();
    }

    /// Draw the list of places under the address field.
    pub(super) fn draw_drop(&mut self) {
        let Some((x0, y0, x1, y1)) = self.drop_box() else { return };
        let s = self.scale;
        let hover = match self.hover {
            Hit::Place(bar::At::Offer(i)) => Some(i),
            _ => None,
        };
        let Some(d) = &self.places.drop else { return };
        let (rows, at) = (d.rows.clone(), d.at);
        let (font, bold, size_px) = (self.ui_font, self.ui_bold, 13.0 * s);
        let c = &mut self.canvas;
        for k in 0..5 {
            let k = k as f32 * s;
            c.fill_rect(x0 - k, y0 - k + 3.0 * s, x1 + k, y1 + k + 3.0 * s, Color { r: 0, g: 0, b: 0, a: 9 });
        }
        rrect(c, x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0, 11.0 * s, FAINT);
        rrect(c, x0, y0, x1, y1, 10.0 * s, Color::WHITE);
        for (i, row) in rows.iter().enumerate() {
            let (top, bottom) = (y0 + 4.0 * s + i as f32 * ROW * s, y0 + 4.0 * s + (i + 1) as f32 * ROW * s);
            let mid = (top + bottom) / 2.0;
            if at == Some(i) || hover == Some(i) {
                rrect(c, x0 + 5.0 * s, top + 1.0 * s, x1 - 5.0 * s, bottom - 1.0 * s, 7.0 * s, if at == Some(i) { EMBER_TINT } else { PAPER_HOVER });
            }
            let (ix, base) = (x0 + 18.0 * s, mid + size_px * 0.36);
            match row.kind {
                Kind::Search => {
                    c.fill_circle(ix, mid - 1.0 * s, 4.6 * s, MUTED);
                    c.fill_circle(ix, mid - 1.0 * s, 3.0 * s, Color::WHITE);
                    line(c, (ix + 3.4 * s, mid + 2.4 * s), (ix + 6.4 * s, mid + 5.4 * s), 1.7 * s, MUTED);
                }
                _ => bar::site_icon(c, &mut self.fonts, bold, &row.url, ix - 8.0 * s, mid - 8.0 * s, s),
            }
            // What stands at the end of the row: that the page is open in a tab, or among the bookmarks.
            let mut end = x1 - 14.0 * s;
            if let Kind::Tab(_) = row.kind {
                let label = "Switch to tab";
                let lw = self.fonts.measure(bold, 11.5 * s, label);
                rrect(c, end - lw - 16.0 * s, mid - 10.0 * s, end, mid + 10.0 * s, 10.0 * s, EMBER_TINT);
                c.text(&mut self.fonts, bold, 11.5 * s, end - lw - 8.0 * s, mid + 11.5 * s * 0.36, label, TEXT, 0.0);
                end -= lw + 24.0 * s;
            }
            if row.marked {
                bar::ribbon(c, end - 6.0 * s, mid, s, EMBER);
                end -= 20.0 * s;
            }
            let old = c.set_clip(x0, top, end, bottom);
            let tx = x0 + 34.0 * s;
            let (main, rest) = match row.kind {
                Kind::Search => (row.title.clone(), " - Search the web".to_string()),
                Kind::Go => (row.title.clone(), String::new()),
                _ => {
                    let shown = crate::places::store::bare(&row.url).trim_end_matches('/').to_string();
                    if row.title.trim().is_empty() { (shown, String::new()) } else { (row.title.clone(), format!(" - {shown}")) }
                }
            };
            c.text(&mut self.fonts, font, size_px, tx, base, &main, TEXT, 0.0);
            let mw = self.fonts.measure(font, size_px, &main);
            c.text(&mut self.fonts, font, size_px, tx + mw, base, &rest, MUTED, 0.0);
            c.restore_clip(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Key {
        Key::Named(match name {
            "Left" => NamedKey::ArrowLeft,
            "Right" => NamedKey::ArrowRight,
            "Home" => NamedKey::Home,
            "End" => NamedKey::End,
            "Backspace" => NamedKey::Backspace,
            _ => NamedKey::Delete,
        })
    }

    #[test]
    fn a_line_is_edited_at_its_caret() {
        let (mut line, mut text, mut clip) = (Line::default(), String::new(), String::new());
        let press = |line: &mut Line, text: &mut String, name: &str, ctrl: bool, shift: bool| line.key(text, &named(name), None, ctrl, shift);
        let type_in = |line: &mut Line, text: &mut String, what: &str| line.key(text, &Key::Character(what.into()), Some(what), false, false);
        assert_eq!(type_in(&mut line, &mut text, "héllo wörld"), Some(true));
        assert_eq!((text.as_str(), line.caret, line.picked()), ("héllo wörld", 13, false));
        // The arrows go by characters, whole ones, and by words with Ctrl.
        press(&mut line, &mut text, "Left", false, false);
        press(&mut line, &mut text, "Left", false, false);
        press(&mut line, &mut text, "Left", false, false);
        assert_eq!(&text[line.caret..], "rld");
        press(&mut line, &mut text, "Left", false, false);
        assert_eq!(&text[line.caret..], "örld");
        type_in(&mut line, &mut text, "X");
        assert_eq!(text, "héllo wXörld");
        press(&mut line, &mut text, "Left", true, false);
        assert_eq!(&text[line.caret..], "wXörld");
        press(&mut line, &mut text, "Left", true, false);
        assert_eq!(line.caret, 0);
        press(&mut line, &mut text, "Right", true, false);
        assert_eq!(&text[..line.caret], "héllo");
        // Shift selects; what is typed takes the place of what is selected.
        press(&mut line, &mut text, "Right", true, true);
        assert_eq!((line.range(), &text[line.range().0..line.range().1]), ((6, 14), " wXörld"));
        type_in(&mut line, &mut text, "!");
        assert_eq!((text.as_str(), line.caret, line.picked()), ("héllo!", 7, false));
        // Home and End; Backspace and Delete, by the character and by the word.
        press(&mut line, &mut text, "Home", false, false);
        assert_eq!(press(&mut line, &mut text, "Backspace", false, false), Some(false), "there is nothing before the start");
        assert_eq!(press(&mut line, &mut text, "Delete", false, false), Some(true));
        assert_eq!(text, "éllo!");
        press(&mut line, &mut text, "End", false, false);
        press(&mut line, &mut text, "Backspace", true, false);
        assert_eq!(text, "", "a word and what follows it go together");
        // What was done is undone, and done again.
        assert!(line.undo(&mut text, true));
        assert_eq!((text.as_str(), line.caret), ("éllo!", 6));
        assert!(line.undo(&mut text, true));
        assert_eq!(text, "héllo!");
        assert!(line.undo(&mut text, false));
        assert_eq!(text, "éllo!");
        // An arrow without Shift lets go of the selection at the end it points to.
        line.all(&text);
        press(&mut line, &mut text, "Left", false, false);
        assert_eq!((line.caret, line.picked()), (0, false));
        line.all(&text);
        press(&mut line, &mut text, "Right", false, false);
        assert_eq!((line.caret, line.picked()), (6, false));
        // Cut, copy and paste are of what is selected, where the caret is.
        text = "one two three".to_string();
        line.sync(&text, false);
        line.word_at(&text, 5);
        assert_eq!(line.range(), (4, 7));
        assert!(!line.edit(&mut text, Edit::Copy, &mut clip) && clip == "two");
        assert!(line.edit(&mut text, Edit::Cut, &mut clip));
        assert_eq!((text.as_str(), line.caret), ("one  three", 4));
        line.edge(&text, true, false);
        assert!(line.edit(&mut text, Edit::Paste, &mut clip));
        assert_eq!((text.as_str(), line.caret), ("twoone  three", 3));
        assert!(!line.edit(&mut text, Edit::Cut, &mut clip), "with nothing selected nothing is cut");
        line.edit(&mut text, Edit::SelectAll, &mut clip);
        assert!(line.leave(&text));
        // A word is the letters and digits together, or what lies between them.
        text = "https://docs.example.org/a_b?q=1".to_string();
        line.sync(&text, false);
        for (at, word) in [(9, "docs"), (6, "://"), (26, "a_b"), (32, "1")] {
            line.word_at(&text, at);
            assert_eq!(&text[line.range().0..line.range().1], word, "{at}");
        }
        // What the rest of the window does to the text is taken in.
        text = "new".to_string();
        line.sync(&text, true);
        assert_eq!(line.range(), (0, 3));
        line.sync(&text, false);
        assert_eq!((line.caret, line.picked()), (3, false));
        assert!(!is_search("example.org") && !is_search("localhost:8000") && is_search("rust book") && is_search("rust"));
        assert_eq!(search_url(" a b&c ").as_str(), "https://html.duckduckgo.com/html/?q=a+b%26c");
    }
}
