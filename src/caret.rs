//! The caret, and its blinking.
//!
//! What draws a caret keeps the pixels that were under it. Whoever shows the picture can then
//! take the caret away and put it back by those few pixels, without anything being drawn again.

use crate::css::Color;
use crate::paint::Canvas;
use std::cell::RefCell;
use std::time::Duration;

/// A caret in a picture: where it is, and its pixels with it and without it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Caret {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    on: Vec<u32>,
    off: Vec<u32>,
}

thread_local! {
    /// The caret drawn last on this thread.
    static DRAWN: RefCell<Option<Caret>> = const { RefCell::new(None) };
}

/// Draw a caret.
pub fn draw(c: &mut Canvas, r: (f32, f32, f32, f32), colour: Color) {
    let room = (r.0, r.1, r.2 + 1.0, r.3 + 1.0);
    let (x, y, w, off) = c.save_rect(room);
    c.fill_rect(r.0, r.1, r.2, r.3, colour);
    let on = c.save_rect(room).3;
    DRAWN.with(|d| *d.borrow_mut() = (w > 0 && on != off).then_some(Caret { x, y, w, on, off }));
}

/// The picture that was just drawn at a place of this one, in its pixels, has a caret of its own.
pub fn inside(c: &Canvas, x: f32, y: f32, caret: &Caret) {
    let (x, y) = ((x * c.scale).round(), (y * c.scale).round());
    if x >= 0.0 && y >= 0.0 {
        DRAWN.with(|d| *d.borrow_mut() = Some(Caret { x: caret.x + x as usize, y: caret.y + y as usize, ..caret.clone() }));
    }
}

pub fn forget() {
    DRAWN.with(|d| d.borrow_mut().take());
}

/// The caret of a picture that is finished. What was drawn over it since stays as it is.
pub fn take(c: &Canvas) -> Option<Caret> {
    DRAWN.with(|d| d.borrow_mut().take()).and_then(|caret| caret.shown(c))
}

impl Caret {
    /// The same as a picture shows it: only the pixels that are still the caret's come and go.
    fn shown(mut self, c: &Canvas) -> Option<Caret> {
        for i in 0..self.on.len() {
            match self.at(c, i).map(|p| c.px[p]) {
                Some(p) if p == self.on[i] => {}
                Some(p) => (self.on[i], self.off[i]) = (p, p),
                None => self.off[i] = self.on[i],
            }
        }
        (self.on != self.off).then_some(self)
    }

    /// Where in a picture one of its pixels is.
    fn at(&self, c: &Canvas, i: usize) -> Option<usize> {
        let (x, y) = (self.x + i % self.w, self.y + i / self.w);
        (x < c.w && y < c.h).then_some(y * c.w + x)
    }

    /// Take the caret out of a picture that has it, or put it back. Nothing else is touched.
    pub fn show(&self, c: &mut Canvas, on: bool) {
        let (from, to) = if on { (&self.off, &self.on) } else { (&self.on, &self.off) };
        for i in 0..from.len() {
            if let Some(p) = self.at(c, i).filter(|&p| c.px[p] == from[i]) {
                c.px[p] = to[i];
            }
        }
    }

    /// The same caret in a picture this one is shown in, further down by so much.
    pub fn moved(&self, down: i64) -> Option<Caret> {
        Some(Caret { y: usize::try_from(self.y as i64 + down).ok()?, ..self.clone() })
    }

    pub fn height(&self) -> usize {
        self.on.len() / self.w.max(1)
    }
}

/// How long the caret shows before it goes, and is gone before it comes again; none if the user
/// has it stay.
pub fn rate() -> Option<Duration> {
    #[cfg(all(windows, not(test)))]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetCaretBlinkTime() -> u32;
        }
        // SAFETY: a plain question to the system.
        match unsafe { GetCaretBlinkTime() } {
            0 => {}
            u32::MAX => return None,
            t => return Some(Duration::from_millis(t as u64)),
        }
    }
    Some(Duration::from_millis(500))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    const WHITE: u32 = 0xFFFF_FFFF;
    const BLACK: u32 = 0xFF00_0000;

    #[test]
    fn a_caret_goes_and_comes_back() {
        let mut c = Canvas::new(20, 20);
        draw(&mut c, (5.0, 4.0, 6.0, 12.0), INK);
        let caret = take(&c).unwrap();
        assert_eq!((c.px[4 * 20 + 5], caret.x, caret.y), (BLACK, 5, 4));
        let with = c.px.clone();
        caret.show(&mut c, false);
        assert!(c.px.iter().all(|&p| p == WHITE));
        caret.show(&mut c, true);
        assert_eq!(c.px, with);
        assert!(take(&c).is_none(), "it is told of once");
    }

    #[test]
    fn what_covers_the_caret_does_not_blink() {
        let mut c = Canvas::new(20, 20);
        draw(&mut c, (5.0, 4.0, 6.0, 12.0), INK);
        let red = Color::rgb(255, 0, 0);
        c.fill_rect(0.0, 0.0, 20.0, 8.0, red);
        let caret = take(&c).unwrap();
        caret.show(&mut c, false);
        assert_eq!((c.px[7 * 20 + 5], c.px[9 * 20 + 5]), (0xFFFF_0000, WHITE));
        // Covered altogether, there is none.
        draw(&mut c, (5.0, 4.0, 6.0, 12.0), INK);
        c.fill_rect(0.0, 0.0, 20.0, 20.0, red);
        assert!(take(&c).is_none());
        // And none where there is no room for it.
        draw(&mut c, (30.0, 4.0, 31.0, 12.0), INK);
        assert!(take(&c).is_none());
    }

    #[test]
    fn the_caret_of_a_picture_in_a_picture() {
        let mut inner = Canvas::new(10, 10);
        draw(&mut inner, (2.0, 2.0, 3.0, 8.0), INK);
        let caret = take(&inner).unwrap();
        let mut outer = Canvas::new(20, 20);
        for (i, p) in inner.px.iter().enumerate() {
            outer.px[(i / 10 + 5) * 20 + i % 10 + 4] = *p;
        }
        inside(&outer, 4.0, 5.0, &caret);
        let of = take(&outer).unwrap();
        assert_eq!((of.x, of.y), (6, 7));
        of.show(&mut outer, false);
        assert!(outer.px.iter().all(|&p| p == WHITE));
        assert!(of.moved(-9).is_none() && of.moved(-7).unwrap().y == 0);
    }
}
