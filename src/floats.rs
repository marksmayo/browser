//! What lies over the page: lists of choices, pickers and messages about fields. Those of a page in a
//! frame may reach out of it. That page draws them by themselves, and the page around it puts them over
//! its own, or hands them on; what is pressed there goes back to the page they are of.

use crate::font::Fonts;
use crate::layout::Image;
use crate::page::Page;
use crate::paint::Canvas;
use std::cell::{Cell, RefCell};
use std::sync::Arc;

/// Left, top, right, bottom.
pub type Rect = (f32, f32, f32, f32);

/// A picture of something that lies over a page in a frame, and where: from the corner of the frame.
#[derive(Clone)]
pub struct Float {
    at: Rect,
    size: (u32, u32),
    rgba: Arc<Vec<u8>>,
}

/// How far the shadows reach.
const EDGE: f32 = 9.0;

thread_local! {
    /// What there is of the window around the page of this thread, if it is in a frame.
    static AROUND: Cell<Option<Rect>> = const { Cell::new(None) };
    /// What was drawn last, until the page around is told of it.
    static DRAWN: RefCell<Option<Vec<Float>>> = const { RefCell::new(None) };
    /// The page around shows some.
    static SHOWN: Cell<bool> = const { Cell::new(false) };
}

pub fn set_around(r: Rect) {
    AROUND.with(|a| a.set(Some(r)));
}

/// What the page around is to be told: the floats there are now, or that there are none any more.
pub fn news() -> Option<Vec<Float>> {
    let all = DRAWN.with(|d| d.borrow_mut().take())?;
    (SHOWN.with(|s| s.replace(!all.is_empty())) || !all.is_empty()).then_some(all)
}

impl Float {
    /// Is a place, from the corner of the frame, on it? Its shadow is not.
    pub fn holds(&self, x: f32, y: f32) -> bool {
        let r = self.at;
        x >= r.0 + EDGE && x < r.2 - EDGE && y >= r.1 + EDGE && y < r.3 - EDGE
    }

    fn paint(&self, canvas: &mut Canvas, by: (f32, f32)) {
        let (r, (w, h)) = (self.at, self.size);
        let mut img = Image::new(w, h, self.rgba.to_vec());
        img.open = false;
        canvas.image(&img, r.0 + by.0, r.1 + by.1, r.2 - r.0, r.3 - r.1);
    }
}

impl Page {
    /// What can be seen around the page, in its own measure: the window, or around a page in a frame
    /// as much of it as that reaches.
    pub(crate) fn room_around(&self) -> Rect {
        let (scroll, vw, vh) = self.view;
        let out = AROUND.with(|a| a.get()).filter(|_| crate::apart::framed()).unwrap_or((0.0, 0.0, vw, vh));
        (out.0, out.1 + scroll, out.2, out.3 + scroll)
    }

    /// Draw what lies over the page; `oy` is how far down the top of the document is.
    pub(crate) fn paint_floats(&self, canvas: &mut Canvas, fonts: &mut Fonts, oy: f32) {
        if !crate::apart::framed() {
            self.paint_popup(canvas, fonts, (0.0, oy));
            self.paint_picker(canvas, fonts, (0.0, oy));
            for (_, at, all) in self.far_floats() {
                all.iter().for_each(|f| f.paint(canvas, (at.0, at.1 + oy)));
            }
            return;
        }
        let list = self.input.popup.as_ref().map(|p| (p.rect.0, p.rect.1, p.rect.0 + p.rect.2, p.rect.1 + p.rect.3 * p.rows as f32));
        let mut out = Vec::new();
        // A picker and a message are not there at a time.
        for (r, of_list) in [(list, true), (self.picker_rect().or_else(|| self.bubble_rect(fonts)), false)] {
            let Some(r) = r else { continue };
            out.extend(self.float(canvas.scale, fonts, (r.0 - EDGE, r.1 - EDGE, r.2 + EDGE, r.3 + EDGE), oy, of_list));
        }
        // Those of the frames in this one are as far from its corner as they are from that of theirs, and as that is.
        for (_, at, all) in self.far_floats() {
            out.extend(all.into_iter().map(|f| Float { at: (f.at.0 + at.0, f.at.1 + at.1 + oy, f.at.2 + at.0, f.at.3 + at.1 + oy), ..f }));
        }
        DRAWN.with(|d| *d.borrow_mut() = Some(out));
    }

    /// Draw a list, or else a picker, by itself. It is drawn on white and on black: what shows of these tells
    /// how much of it can be seen through.
    fn float(&self, scale: f32, fonts: &mut Fonts, r: Rect, oy: f32, list: bool) -> Option<Float> {
        let (w, h) = (((r.2 - r.0) * scale).ceil(), ((r.3 - r.1) * scale).ceil());
        if !(1.0..8192.0).contains(&w) || !(1.0..8192.0).contains(&h) {
            return None;
        }
        let mut on = |back: u8| {
            let mut c = Canvas::new(w as usize, h as usize);
            c.scale = scale;
            c.fill_rect(0.0, 0.0, w, h, crate::css::Color::rgb(back, back, back));
            let by = (-r.0, -r.1);
            if list { self.paint_popup(&mut c, fonts, by) } else { self.paint_picker(&mut c, fonts, by) }
            c.px
        };
        let (white, black) = (on(255), on(0));
        let mut rgba = Vec::with_capacity(white.len() * 4);
        for (w, b) in white.into_iter().zip(black) {
            let part = |p: u32, by: u32| (p >> by & 255) as i32;
            let a = (255 - (part(w, 8) - part(b, 8))).clamp(0, 255);
            rgba.extend([16, 8, 0].map(|by| if a == 0 { 0 } else { (part(b, by) * 255 / a).min(255) as u8 }));
            rgba.push(a as u8);
        }
        let at = (r.0, r.1 + oy, r.0 + w / scale, r.1 + oy + h / scale);
        Some(Float { at, size: (w as u32, h as u32), rgba: Arc::new(rgba) })
    }
}
