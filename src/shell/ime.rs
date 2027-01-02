//! Input methods: what the system's says goes to whatever has the keyboard, be it a line of the
//! window's own or the page, and the system is told whether that takes text and where its caret is.

use super::omnibox::Line;
use super::*;
use crate::ime::{Preedit, Rect, Step};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::Ime;

/// What takes the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum To {
    /// The page of this tab, as of this load.
    Page(usize, u64),
    Address,
    Find,
    /// A field of the bubble for a bookmark.
    Bubble(usize),
    /// The field of a dialog of the page.
    Dialog,
    /// A field of the developer tools, or their console.
    Tools,
}

pub(super) struct Method {
    /// The system was told that text may be put together, and where.
    pub allowed: bool,
    pub area: Option<Rect>,
    /// What has text being put together in it.
    pub open: Option<To>,
    /// It is to be emptied, unless what comes next is the text for good.
    clear: bool,
    /// It was ended here: what the input method still says of it is not heard.
    over: bool,
    /// The key that the next of it comes from has been told.
    keyed: bool,
    /// The system does not tell of such keys, so that they have to be made up for the page.
    pub silent: bool,
    /// What is being put together in the developer tools.
    tools: Option<Preedit>,
    /// Where the line of the window's own that was drawn last has its caret.
    pub spot: Option<Rect>,
}

impl Method {
    pub fn new() -> Method {
        Method { allowed: false, area: None, open: None, clear: false, over: false, keyed: false, silent: !cfg!(windows), tools: None, spot: None }
    }
}

impl App {
    /// What takes text just now.
    pub(super) fn ime_to(&self) -> Option<To> {
        let tab = &self.tabs[self.active];
        if self.asking.is_some() || self.menu.is_some() || !self.places.pops.is_empty() {
            return None;
        }
        if tab.dialog.is_some() && self.dialog_typing().is_some() {
            return Some(To::Dialog);
        }
        if let Some(b) = &self.places.bubble {
            return (b.focus < b.fields.len()).then_some(To::Bubble(b.focus));
        }
        if self.editing {
            return Some(To::Address);
        }
        if self.places.keys.is_some() {
            return None;
        }
        if self.finding() {
            return Some(To::Find);
        }
        if let Some(typing) = self.dev_typing() {
            return typing.then_some(To::Tools);
        }
        (tab.dialog.is_none() && tab.loading.is_none() && tab.frame.as_ref().is_some_and(|f| f.place.is_some())).then_some(To::Page(self.active, tab.load_id))
    }

    /// The line of the window's own that takes text, with the text.
    fn ime_line(&mut self, to: To) -> Option<(&mut String, &mut Line)> {
        match to {
            To::Address => Some((&mut self.address, &mut self.places.line)),
            To::Find => self.tabs[self.active].find.as_mut().map(|b| (&mut b.text, &mut b.line)),
            To::Bubble(i) => self.places.bubble.as_mut().and_then(|b| b.typed(i)),
            To::Dialog => self.tabs[self.active].dialog.as_mut().map(|d| d.typed()),
            To::Page(..) | To::Tools => None,
        }
    }

    /// Something happened in the window. Answers whether it was the input method's.
    pub(super) fn ime_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::Ime(ime) => {
                self.ime_says(ime);
                return true;
            }
            // A press elsewhere ends it. In the page that is for the page to see to.
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } if !matches!(self.ime.open, Some(To::Page(..))) => self.ime_end(),
            WindowEvent::Focused(false) => self.ime_end(),
            _ => {}
        }
        false
    }

    pub(super) fn ime_says(&mut self, ime: &Ime) {
        match ime {
            Ime::Enabled => self.ime.over = false,
            // The text for good comes after this, if there is any.
            Ime::Preedit(text, _) if text.is_empty() => self.ime.clear = self.ime.open.is_some(),
            Ime::Preedit(text, part) => {
                (self.ime.clear, self.ime.over) = (false, false);
                self.steady();
                self.ime_follow();
                let Some(to) = self.ime_to() else { return };
                self.ime.open = Some(to);
                self.ime_put(to, Preedit::new(text, *part));
            }
            Ime::Commit(text) => {
                self.ime.clear = false;
                self.steady();
                self.ime_follow();
                if std::mem::take(&mut self.ime.over) {
                    return;
                }
                let was = self.ime.open;
                if let Some(to) = self.ime_to().filter(|_| was.is_some() || !text.is_empty()) {
                    self.ime_type(to, crate::ime::clean(text));
                }
                self.ime.open = None;
            }
            Ime::Disabled => self.ime.clear = self.ime.open.is_some(),
        }
        self.redraw();
    }

    /// Show what is being put together where it will go.
    fn ime_put(&mut self, to: To, p: Preedit) {
        match to {
            To::Page(i, _) => self.ime_keyed(i, Step::Preedit(p)),
            To::Tools => self.ime.tools = Some(p).filter(|p| !p.text.is_empty()),
            _ => {
                if to == To::Address {
                    self.hint = None;
                }
                if let Some((_, line)) = self.ime_line(to) {
                    line.preedit = Some(p).filter(|p| !p.text.is_empty());
                }
            }
        }
    }

    /// Type text for good: in the window's own lines as if a key had typed it.
    fn ime_type(&mut self, to: To, text: String) {
        if let To::Page(i, _) = to {
            return self.ime_keyed(i, Step::Commit(text));
        }
        self.ime_put(to, Preedit::default());
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if !text.is_empty() {
            let held = std::mem::replace(&mut self.mods, ModifiersState::empty());
            self.ime.open = None;
            self.key_event(&Key::Unidentified(winit::keyboard::NativeKey::Unidentified), Some(&text), true, false);
            self.mods = held;
        }
    }

    /// Tell the page, and before that of the key it comes from, if the system keeps that to itself.
    fn ime_keyed(&mut self, i: usize, step: Step) {
        let Some(tab) = self.tabs.get(i) else { return };
        let made = self.ime.silent && self.ime.open.is_some() && !self.ime.keyed;
        self.ime.keyed = false;
        let key = |down| Cmd::Key { name: "Process".into(), text: String::new(), mods: self.held(), down };
        if made {
            tab.remote.send(key(true));
        }
        tab.remote.send(Cmd::Compose(step));
        if made {
            tab.remote.send(key(false));
        }
    }

    /// A key went down. Answers whether it is the input method's alone.
    pub(super) fn ime_key(&mut self, key: &Key) -> bool {
        (self.ime.keyed, self.ime.over) = (true, false);
        let process = matches!(key, Key::Named(NamedKey::Process));
        match self.ime.open {
            None => process && !matches!(self.ime_to(), Some(To::Page(..))),
            Some(To::Page(..)) => false,
            Some(_) if matches!(key, Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::AltGraph | NamedKey::Super)) => false,
            Some(_) if self.mods.control_key() || self.mods.alt_key() || self.mods.super_key() => {
                self.ime_end();
                false
            }
            Some(_) => true,
        }
    }

    /// Something other than the input method ends what is being put together: it stays as it is.
    pub(super) fn ime_end(&mut self) {
        let Some(to) = self.ime.open.take() else { return };
        self.ime.clear = false;
        match to {
            To::Page(i, load) => {
                if let Some(tab) = self.tabs.get(i).filter(|t| t.load_id == load) {
                    tab.remote.send(Cmd::Compose(Step::End));
                }
            }
            // What was open is no longer, or is another tab's: there is nowhere for it to go.
            _ if self.ime_to() != Some(to) => self.ime_forget(),
            To::Tools => {
                if let Some(p) = self.ime.tools.take() {
                    self.ime_type(to, p.text);
                }
            }
            _ => {
                if let Some(p) = self.ime_line(to).and_then(|(_, line)| line.preedit.take()) {
                    self.ime_type(to, p.text);
                }
            }
        }
        self.ime_let_go();
        self.redraw();
    }

    /// Nothing is being put together in any line of the window's own.
    fn ime_forget(&mut self) {
        self.ime.tools = None;
        self.places.line.preedit = None;
        if let Some(b) = &mut self.places.bubble {
            b.line.preedit = None;
        }
        for tab in &mut self.tabs {
            if let Some(b) = &mut tab.find {
                b.line.preedit = None;
            }
            if let Some(d) = &mut tab.dialog {
                d.typed().1.preedit = None;
            }
        }
    }

    /// The page of a tab ended it: a press in the field, or a script that changed what is there.
    pub(super) fn ime_ended(&mut self, i: usize) {
        if matches!(self.ime.open, Some(To::Page(at, _)) if at == i) {
            self.ime.open = None;
            self.ime.clear = false;
            self.ime_let_go();
        }
    }

    /// Have the input method forget what it was putting together.
    fn ime_let_go(&mut self) {
        self.ime.over = true;
        // Forbidding it for a moment (see `ime_tick`) has it start afresh.
        if std::mem::take(&mut self.ime.allowed) {
            self.ime.area = None;
            if let Some(w) = &self.window {
                cancel(w);
                w.set_ime_allowed(false);
            }
        }
    }

    /// See whether the keyboard has gone elsewhere meanwhile.
    fn ime_follow(&mut self) {
        if self.ime.open.is_some() && self.ime.open != self.ime_to() {
            self.ime_end();
        }
    }

    /// Between events: what was to be emptied is, and the system is told what it should know.
    pub(super) fn ime_tick(&mut self) {
        self.ime_follow();
        if std::mem::take(&mut self.ime.clear) {
            if let Some(to) = self.ime.open {
                self.ime_put(to, Preedit::default());
                self.ime.open = None;
                self.redraw();
            }
        }
        let to = self.ime_to();
        if to.is_some() != self.ime.allowed {
            (self.ime.allowed, self.ime.area) = (to.is_some(), None);
            if let Some(w) = &self.window {
                w.set_ime_allowed(to.is_some());
            }
        }
        let Some(r) = to.and_then(|to| self.ime_area(to)).filter(|r| self.ime.area != Some(*r)) else { return };
        self.ime.area = Some(r);
        if let Some(w) = &self.window {
            w.set_ime_cursor_area(PhysicalPosition::new(r.0.round() as i32, r.1.round() as i32), PhysicalSize::new((r.2 - r.0).ceil().max(1.0) as u32, (r.3 - r.1).ceil().max(1.0) as u32));
        }
    }

    /// Where in the window the caret is, in its pixels.
    fn ime_area(&self, to: To) -> Option<Rect> {
        if !matches!(to, To::Page(..)) {
            return self.ime.spot;
        }
        let tab = &self.tabs[self.active];
        let f = tab.frame.as_ref()?;
        let r = f.place?.0?;
        // As `render` has the picture, which may be for another place down the page; and never outside of it.
        let top = self.chrome();
        let down = top + ((f.scroll - tab.scroll) * f.scale).round();
        let (w, h) = (self.canvas.w as f32, (self.canvas.h as f32 - self.dev_h()).max(top));
        let (x, y) = (|x: f32| x.clamp(0.0, w), |y: f32| (y + down).clamp(top, h));
        Some((x(r.0), y(r.1), x(r.2), y(r.3)))
    }

    /// Put into a text of the developer tools what is being put together there, for it to be drawn.
    pub(super) fn ime_tools(&self, text: &mut String, caret: &mut usize) {
        let Some(p) = &self.ime.tools else { return };
        let at = text.char_indices().nth(*caret).map_or(text.len(), |c| c.0);
        text.insert_str(at, &p.text);
        *caret += p.text[..p.caret()].chars().count();
    }

    /// Underline it there, before the caret that was just drawn.
    pub(super) fn ime_tools_line(&mut self, cw: f32) {
        let (Some(p), Some(r)) = (&self.ime.tools, crate::ime::take()) else { return };
        let before = p.text[..p.caret()].chars().count() as f32 * cw;
        let after = p.text[p.caret()..].chars().count() as f32 * cw;
        self.canvas.fill_rect((r.0 - before).max(0.0), r.3, r.0 + after, r.3 + self.scale.max(1.0), TEXT);
        crate::ime::at(&self.canvas, r);
    }
}

/// Windows has the input method go on after it is no longer allowed, unless it is told.
#[cfg(windows)]
fn cancel(w: &Window) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "imm32")]
    unsafe extern "system" {
        fn ImmGetContext(window: isize) -> isize;
        fn ImmNotifyIME(context: isize, action: u32, index: u32, value: u32) -> i32;
        fn ImmReleaseContext(window: isize, context: isize) -> i32;
    }
    let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) else { return };
    // SAFETY: the window lives as long as `w`, and this is its thread; a context is given back once.
    unsafe {
        let context = ImmGetContext(h.hwnd.get());
        if context != 0 {
            // NI_COMPOSITIONSTR, CPS_CANCEL
            ImmNotifyIME(context, 0x15, 4, 0);
            ImmReleaseContext(h.hwnd.get(), context);
        }
    }
}

#[cfg(not(windows))]
fn cancel(_: &Window) {}
