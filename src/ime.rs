//! Input methods: text that is put together before it is typed, as Chinese, Japanese and Korean are,
//! and letters with a dead key before them.
//!
//! The window hears from the system's input method (`shell/ime.rs`) and passes it on to whatever has
//! the keyboard: a line of its own, or the page (`interact/compose.rs`), which may pass it on to a
//! frame. Whoever draws the field says where the caret is, so that the list of what can be chosen
//! from stands there.

use crate::css::Color;
use crate::layout::Field;
use crate::paint::Canvas;
use std::cell::Cell;

/// Left, top, right and bottom.
pub type Rect = (f32, f32, f32, f32);

/// Text that is being put together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preedit {
    pub text: String,
    /// The part being converted, or the caret if its ends are one: in bytes, always between two
    /// characters. Without it no caret shows.
    pub part: Option<(usize, usize)>,
}

impl Preedit {
    /// What an input method says may be out of bounds, the wrong way round or within a character.
    pub fn new(text: &str, part: Option<(usize, usize)>) -> Preedit {
        let text = clean(text);
        let whole = |i: usize| (0..=i.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
        let part = part.map(|(a, b)| (whole(a.min(b)), whole(a.max(b))));
        Preedit { text, part }
    }

    /// The part in characters.
    pub fn chars(&self) -> Option<(usize, usize)> {
        self.part.map(|(a, b)| (self.text[..a].chars().count(), self.text[..b].chars().count()))
    }

    /// Where the caret stands, in bytes.
    pub fn caret(&self) -> usize {
        self.part.map_or(self.text.len(), |p| p.1)
    }
}

/// Text without the control characters that no input method has reason to send; lines may end.
pub fn clean(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

/// What the input method does next.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The text put together so far. None of it is left if it is empty.
    Preedit(Preedit),
    /// This is typed, in place of what was put together.
    Commit(String),
    /// The input method is no longer heard: what was put together stays as it is.
    End,
}

/// What has the keyboard takes text from an input method; and where its caret is in the picture, in
/// pixels, if it can be seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place(pub Option<Rect>);

thread_local! {
    /// Where the field drawn last on this thread has its caret.
    static AT: Cell<Option<Rect>> = const { Cell::new(None) };
}

/// A field was drawn whose caret is here, in the canvas's own units.
pub fn at(c: &Canvas, r: Rect) {
    AT.with(|a| a.set(Some((r.0 * c.scale, r.1 * c.scale, r.2 * c.scale, r.3 * c.scale))));
}

/// The picture that was just drawn at a place of this one has the field.
pub fn inside(c: &Canvas, x: f32, y: f32, r: Rect) {
    let (x, y) = (x * c.scale, y * c.scale);
    AT.with(|a| a.set(Some((r.0 + x, r.1 + y, r.2 + x, r.3 + y))));
}

pub fn take() -> Option<Rect> {
    AT.with(|a| a.take())
}

/// Underline a piece of what is being put together. The list of what can be chosen from belongs to
/// the part being converted, which has a strong line.
pub fn under(c: &mut Canvas, r: Rect, strong: bool, ink: Color) {
    c.fill_rect(r.0, r.3 - if strong { 2.0 } else { 1.0 }, r.2, r.3, ink);
    if strong {
        at(c, (r.0, r.1, r.0 + 1.0, r.3));
    }
}

/// Underline what is being put together in a field of the page, the part being converted more
/// strongly, and note where the caret is.
pub fn mark(c: &mut Canvas, f: &Field, (ox, oy): (f32, f32), ink: Color) {
    for (r, strong) in &f.composed {
        under(c, (r.0 + ox, r.1 + oy, r.2 + ox, r.3 + oy), *strong, ink);
    }
    let (x, y, h) = f.spot.unwrap_or(f.caret);
    at(c, (x + ox, y + oy, x + ox + 1.0, y + oy + h));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_in_hand_is_brought_within_the_text() {
        let part = |p| Preedit::new("aにほ", p).part;
        assert_eq!(part(None), None);
        assert_eq!(part(Some((1, 4))), Some((1, 4)));
        assert_eq!(part(Some((4, 1))), Some((1, 4)), "the wrong way round");
        assert_eq!(part(Some((2, 6))), Some((1, 4)), "within a character");
        assert_eq!(part(Some((5, 99))), Some((4, 7)), "past the end");
        assert_eq!(part(Some((usize::MAX, usize::MAX))), Some((7, 7)));
        assert_eq!(Preedit::new("", Some((3, 9))).part, Some((0, 0)));
        let p = Preedit::new("aにほ", Some((1, 4)));
        assert_eq!((p.chars(), p.caret()), (Some((1, 2)), 4));
        assert_eq!(Preedit::new("にほ", None).caret(), 6);
        assert_eq!(Preedit::new("a\u{7}b\r\nc\rd\u{1b}", None).text, "ab\nc\nd");
    }

    #[test]
    fn the_caret_is_told_in_pixels() {
        let mut c = Canvas::new(10, 10);
        c.scale = 2.0;
        assert_eq!(take(), None);
        at(&c, (1.0, 2.0, 3.0, 4.0));
        assert_eq!(take(), Some((2.0, 4.0, 6.0, 8.0)));
        assert_eq!(take(), None, "only once");
        inside(&c, 10.0, 20.0, (1.0, 2.0, 3.0, 4.0));
        assert_eq!(take(), Some((21.0, 42.0, 23.0, 44.0)));
    }
}
