//! The caret comes and goes while the window is in front, and stands still while the user types.
//! Only its own few pixels are changed for it, in what the window shows already.

use super::App;
use std::num::NonZeroU32;
use std::time::Instant;

impl App {
    /// The user did something: the caret shows, and goes only after its time.
    pub(super) fn steady(&mut self) {
        self.caret_from = Instant::now();
    }

    pub(super) fn in_front(&mut self, yes: bool) {
        self.focused = yes;
        self.steady();
        self.redraw();
    }

    /// Whether the caret is to show now, and when that changes next.
    fn caret_due(&self) -> (bool, Option<Instant>) {
        if !self.focused {
            return (false, None);
        }
        let Some(rate) = crate::caret::rate() else { return (true, None) };
        let turns = (self.caret_from.elapsed().as_millis() / rate.as_millis().max(1)) as u32;
        (turns % 2 == 0, Some(self.caret_from + rate * (turns + 1)))
    }

    /// The window was drawn anew, with the page's caret or one in a line of the window's own.
    pub(super) fn caret_drawn(&mut self) {
        self.ime.spot = crate::ime::take();
        let own = crate::caret::take(&self.canvas);
        self.caret = own.or_else(|| self.caret.take());
        self.caret_on = self.caret_due().0;
        if let Some(c) = self.caret.as_ref().filter(|_| !self.caret_on) {
            c.show(&mut self.canvas, false);
        }
    }

    /// Let the caret come or go if it is time. Answers when it is next.
    pub(super) fn blink(&mut self) -> Option<Instant> {
        let caret = self.caret.clone()?;
        let (on, next) = self.caret_due();
        if on != self.caret_on {
            self.caret_on = on;
            caret.show(&mut self.canvas, on);
            self.show_part(caret.x, caret.y, caret.w, caret.height());
        }
        next
    }

    /// Bring a part of the canvas to the screen.
    fn show_part(&mut self, x: usize, y: usize, w: usize, h: usize) {
        let Some(mut buf) = self.surface.as_mut().and_then(|s| s.buffer_mut().ok()) else { return };
        let (cw, ch) = (self.canvas.w, self.canvas.h);
        if buf.len() != self.canvas.px.len() {
            return;
        }
        let (x1, y1) = ((x + w).min(cw), (y + h).min(ch));
        let (Some(width), Some(height)) = (NonZeroU32::new(x1.saturating_sub(x) as u32), NonZeroU32::new(y1.saturating_sub(y) as u32)) else { return };
        // Some systems hand out a buffer that does not hold what is on the screen.
        if buf.age() == 1 {
            for row in y..y1 {
                buf[row * cw + x..row * cw + x1].copy_from_slice(&self.canvas.px[row * cw + x..row * cw + x1]);
            }
        } else {
            buf.copy_from_slice(&self.canvas.px);
        }
        let _ = buf.present_with_damage(&[softbuffer::Rect { x: x as u32, y: y as u32, width, height }]);
    }
}
