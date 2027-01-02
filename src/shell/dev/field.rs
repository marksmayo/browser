//! Text being typed in the tools: the console's line, a value being changed where it is shown, a
//! filter. One way of taking the keys and one way of drawing serve them all.

use super::*;

/// What a key did to a text being typed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Typed {
    /// Nothing: the key is not the text's.
    No,
    /// The place of typing moved, or the key was the text's and changed nothing.
    Moved,
    Changed,
}

pub(super) fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |c| c.0)
}

/// The line the caret is on and how far along it, and where each line begins, all in characters.
fn lines_of(text: &str, caret: usize) -> (usize, usize, Vec<usize>) {
    let mut starts = vec![0];
    for (i, c) in text.chars().enumerate() {
        if c == '\n' {
            starts.push(i + 1);
        }
    }
    let line = starts.iter().rposition(|s| *s <= caret).unwrap_or(0);
    (line, caret - starts[line], starts)
}

/// Let a key act on a text and on the place in it where typing goes (counted in characters).
/// `typed` is what the key types. With `ctrl` only pasting and going by words are the text's.
/// In a text of several lines the arrows go up and down in it.
pub(super) fn type_key(text: &mut String, caret: &mut usize, key: &Key, typed: &str, ctrl: bool, lines: bool) -> Typed {
    let n = text.chars().count();
    *caret = (*caret).min(n);
    let chars = |t: &str| t.chars().collect::<Vec<char>>();
    // Where the word before or after a place begins or ends.
    let word = |t: &str, from: usize, back: bool| {
        let c = chars(t);
        let mut i = from;
        if back {
            while i > 0 && !c[i - 1].is_alphanumeric() {
                i -= 1;
            }
            while i > 0 && c[i - 1].is_alphanumeric() {
                i -= 1;
            }
        } else {
            while i < c.len() && !c[i].is_alphanumeric() {
                i += 1;
            }
            while i < c.len() && c[i].is_alphanumeric() {
                i += 1;
            }
        }
        i
    };
    match key {
        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("v") => {
            let Ok(t) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) else { return Typed::Moved };
            let t: String = t.chars().filter(|c| *c != '\r').map(|c| if c == '\n' && lines { c } else if c.is_control() { ' ' } else { c }).collect();
            text.insert_str(byte_at(text, *caret), &t);
            *caret += t.chars().count();
            Typed::Changed
        }
        Key::Named(NamedKey::ArrowLeft) if ctrl => {
            *caret = word(text, *caret, true);
            Typed::Moved
        }
        Key::Named(NamedKey::ArrowRight) if ctrl => {
            *caret = word(text, *caret, false);
            Typed::Moved
        }
        Key::Named(NamedKey::Backspace) if ctrl => {
            let from = word(text, *caret, true);
            text.replace_range(byte_at(text, from)..byte_at(text, *caret), "");
            *caret = from;
            Typed::Changed
        }
        _ if ctrl => Typed::No,
        Key::Named(NamedKey::Backspace) => {
            if *caret == 0 {
                return Typed::Moved;
            }
            text.remove(byte_at(text, *caret - 1));
            *caret -= 1;
            Typed::Changed
        }
        Key::Named(NamedKey::Delete) => {
            let at = byte_at(text, *caret);
            if at >= text.len() {
                return Typed::Moved;
            }
            text.remove(at);
            Typed::Changed
        }
        Key::Named(NamedKey::ArrowLeft) => {
            *caret = caret.saturating_sub(1);
            Typed::Moved
        }
        Key::Named(NamedKey::ArrowRight) => {
            *caret = (*caret + 1).min(n);
            Typed::Moved
        }
        Key::Named(NamedKey::Home | NamedKey::End) => {
            let (line, _, starts) = lines_of(text, *caret);
            *caret = if matches!(key, Key::Named(NamedKey::Home)) { starts[line] } else { starts.get(line + 1).map_or(n, |s| s - 1) };
            Typed::Moved
        }
        Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) if lines => {
            let (line, col, starts) = lines_of(text, *caret);
            let to = if matches!(key, Key::Named(NamedKey::ArrowUp)) { line.checked_sub(1) } else { Some(line + 1).filter(|l| *l < starts.len()) };
            let Some(to) = to else { return Typed::No };
            let len = starts.get(to + 1).map_or(n, |s| s - 1) - starts[to];
            *caret = starts[to] + col.min(len);
            Typed::Moved
        }
        Key::Named(named) if !matches!(named, NamedKey::Space) => Typed::No,
        _ if !typed.is_empty() => {
            text.insert_str(byte_at(text, *caret), typed);
            *caret += typed.chars().count();
            Typed::Changed
        }
        _ => Typed::No,
    }
}

impl Pen<'_> {
    /// A box to type in, on the line that starts at `y`, with its text and where the typing stands.
    /// A text longer than the box shows the part the typing is in.
    pub(super) fn field(&mut self, x0: f32, y: f32, x1: f32, h: f32, text: &str, caret: Option<usize>, hint: &str) {
        let s = self.s;
        self.c.fill_rect(x0 - 3.0 * s, y, x1, y + h, Color::WHITE);
        let edge = if caret.is_some() { EMBER } else { RULE };
        for (a, b, c, d) in [(x0 - 3.0 * s, y, x1, y + 1.0), (x0 - 3.0 * s, y + h - 1.0, x1, y + h), (x0 - 3.0 * s, y, x0 - 3.0 * s + 1.0, y + h), (x1 - 1.0, y, x1, y + h)] {
            self.c.fill_rect(a, b, c, d, edge);
        }
        let old = self.c.set_clip(x0 - 2.0 * s, y, x1 - 1.0, y + h);
        let cols = (((x1 - x0 - 4.0 * s) / self.cw) as usize).max(1);
        let at = caret.unwrap_or(0);
        let skip = at.saturating_sub(cols.saturating_sub(1));
        let shown: String = text.chars().skip(skip).take(cols + 1).map(|c| if c == '\n' { '\u{21b5}' } else { c }).collect();
        let ty = y + (h - LINE * s) / 2.0;
        if text.is_empty() && caret.is_none() {
            self.label(x0, ty, hint, FAINT, false);
        }
        self.code(x0, ty, &shown, TEXT);
        if caret.is_some() {
            let cx = x0 + (at - skip) as f32 * self.cw;
            self.c.fill_rect(cx, ty + 2.0 * s, cx + (1.5 * s).max(1.0), ty + LINE * s - 2.0 * s, EMBER);
            crate::ime::at(self.c, (cx, ty + 2.0 * s, cx + 1.0, ty + LINE * s - 2.0 * s));
        }
        self.c.restore_clip(old);
    }

    /// A box of several lines to type in: the text line by line from `top`, and where the typing stands.
    pub(super) fn area(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, text: &str, caret: usize) {
        let s = self.s;
        let line = (LINE * s).round().max(1.0);
        self.c.fill_rect(x0 - 3.0 * s, y0, x1, y1, Color::WHITE);
        for (a, b, c, d) in [(x0 - 3.0 * s, y0, x1, y0 + 1.0), (x0 - 3.0 * s, y1 - 1.0, x1, y1), (x0 - 3.0 * s, y0, x0 - 3.0 * s + 1.0, y1), (x1 - 1.0, y0, x1, y1)] {
            self.c.fill_rect(a, b, c, d, EMBER);
        }
        let old = self.c.set_clip(x0 - 2.0 * s, y0 + 1.0, x1 - 1.0, y1 - 1.0);
        let (at, col, _) = lines_of(text, caret.min(text.chars().count()));
        let rows = (((y1 - y0) / line) as usize).max(1);
        let cols = (((x1 - x0 - 4.0 * s) / self.cw) as usize).max(1);
        // The line the typing is on stays in sight, and so does the place in it.
        let (top, skip) = ((at + 1).saturating_sub(rows), col.saturating_sub(cols.saturating_sub(1)));
        for (i, l) in text.split('\n').enumerate().skip(top).take(rows + 1) {
            let y = y0 + (i - top) as f32 * line;
            let shown: String = l.chars().skip(skip).take(cols + 1).collect();
            self.code(x0, y, &shown, TEXT);
            if i == at {
                let cx = x0 + (col - skip) as f32 * self.cw;
                self.c.fill_rect(cx, y + 2.0 * s, cx + (1.5 * s).max(1.0), y + line - 2.0 * s, EMBER);
                crate::ime::at(self.c, (cx, y + 2.0 * s, cx + 1.0, y + line - 2.0 * s));
            }
        }
        self.c.restore_clip(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_type_into_a_text_and_move_about_in_it() {
        let (mut t, mut at) = (String::from("one two"), 7);
        let key = |t: &mut String, at: &mut usize, k: NamedKey, ctrl: bool| type_key(t, at, &Key::Named(k), "", ctrl, true);
        assert_eq!(key(&mut t, &mut at, NamedKey::ArrowLeft, true), Typed::Moved);
        assert_eq!(at, 4);
        assert_eq!(type_key(&mut t, &mut at, &Key::Character("x".into()), "x", false, true), Typed::Changed);
        assert_eq!((t.as_str(), at), ("one xtwo", 5));
        assert_eq!(key(&mut t, &mut at, NamedKey::Backspace, true), Typed::Changed);
        assert_eq!((t.as_str(), at), ("one two", 4));
        assert_eq!(type_key(&mut t, &mut at, &Key::Character("a".into()), "a", true, true), Typed::No, "with Ctrl a letter is the window's");
        assert_eq!(type_key(&mut t, &mut at, &Key::Named(NamedKey::Space), " ", false, true), Typed::Changed);
        assert_eq!(key(&mut t, &mut at, NamedKey::F5, false), Typed::No);
        // Several lines: up and down keep the place along the line where they can; at the first and last they are not the text's.
        let (mut t, mut at) = (String::from("abcd\nxy\nlonger"), 3);
        assert_eq!(key(&mut t, &mut at, NamedKey::ArrowUp, false), Typed::No);
        assert_eq!((key(&mut t, &mut at, NamedKey::ArrowDown, false), at), (Typed::Moved, 7));
        assert_eq!((key(&mut t, &mut at, NamedKey::ArrowDown, false), at), (Typed::Moved, 10));
        assert_eq!(key(&mut t, &mut at, NamedKey::ArrowDown, false), Typed::No);
        assert_eq!((key(&mut t, &mut at, NamedKey::Home, false), at), (Typed::Moved, 8));
        assert_eq!((key(&mut t, &mut at, NamedKey::End, false), at), (Typed::Moved, 14));
        assert_eq!((key(&mut t, &mut at, NamedKey::ArrowUp, false), at), (Typed::Moved, 7));
        assert_eq!((key(&mut t, &mut at, NamedKey::End, false), at), (Typed::Moved, 7));
        assert_eq!(type_key(&mut t, &mut at, &Key::Named(NamedKey::ArrowUp), "", false, false), Typed::No, "a text of one line leaves them alone");
    }
}
