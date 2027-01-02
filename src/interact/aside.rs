//! The other button of the pointer, and the keys that do the same: the page is sent `contextmenu`,
//! and unless it says otherwise the window is told what is there, for the menu it opens.
//!
//! What a menu was last opened at is kept here, as its entries for pictures, frames and saving are
//! about that, whatever the page has done since.

use super::*;

/// On Windows the event, and the menu, come as the button is let go; elsewhere as it goes down.
pub const ON_RELEASE: bool = cfg!(windows);

/// No more of the selected text than this is told, for looking it up.
const MOST: usize = 500;

/// The other button went down or up at a point of the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub x: f32,
    pub y: f32,
    pub down: bool,
    pub mods: u32,
    /// The window would open its menu now: what is there is told with this number.
    pub ask: Option<u64>,
}

/// What is under a place of the page, for the menu that opens there.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Spot {
    /// The number it was asked for with.
    pub id: u64,
    /// Where the menu is to open, in the document: told when a key asked for it.
    pub at: Option<(f32, f32)>,
    pub link: Option<Url>,
    /// The link can be gone to from the menu, and what it points at can be fetched and kept.
    pub goes: bool,
    /// The address of the picture there.
    pub picture: Option<Url>,
    /// There is a picture that was drawn by a script, and has no address.
    pub drawn: bool,
    pub editable: Editable,
    /// The word there is not in the dictionary.
    pub slip: Option<crate::spell::Slip>,
    /// What is selected, for looking it up.
    pub text: String,
    /// It is in a frame, and that shows what is at this address.
    pub framed: bool,
    pub frame: Option<Url>,
}

/// What a menu was last opened at, as the page knows it.
#[derive(Default)]
pub(crate) struct Place {
    link: Option<(Url, String)>,
    picture: Option<(NodeId, Option<Url>)>,
    /// The address of the document there.
    home: Option<Url>,
    /// The element of the frame that shows that document, if it is not the page's own.
    frame: Option<NodeId>,
}

/// What is to be kept in a file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Want {
    /// What the link that the menu was opened at points to.
    Link,
    /// The picture there.
    Picture,
    /// The document of the page, as its server sent it.
    Page,
}

/// It, with the name to offer for the file.
pub struct Got {
    pub name: String,
    pub bytes: Vec<u8>,
    pub from: Url,
    /// It comes from a server, and is on its way already: there are no bytes here.
    pub job: Option<std::sync::Arc<crate::downloads::Job>>,
}

/// Who is told what came of it. That may be on any thread.
pub type Tell = Box<dyn FnOnce(Result<Got, String>) + Send>;

/// May something at an address be gone to, or fetched, because the user chose it in a menu of a page
/// at another? Not what runs in the page or opens a program; and files of the user's only from a file.
fn may(url: &Url, from: &Url) -> bool {
    matches!(url.scheme(), "http" | "https" | "data" | "blob") || (url.scheme() == "file" && from.scheme() == "file") || (url.scheme() == "about" && from.scheme() == "about")
}

/// The address of a document that a tab of its own can show.
pub(crate) fn openable(url: &Url) -> Option<Url> {
    Some(url.clone()).filter(|u| matches!(u.scheme(), "http" | "https" | "file" | "data" | "blob"))
}

impl Page {
    /// The other button went down or up. Answers what is there if the menu of the window is to open.
    pub fn other_button(&mut self, net: &mut Net, fonts: &mut Fonts, t: &Turn) -> Option<Spot> {
        let held = std::mem::replace(&mut self.input.mods, t.mods);
        let spot = self.turned(net, fonts, t);
        self.input.mods = held;
        spot
    }

    fn turned(&mut self, net: &mut Net, fonts: &mut Fonts, t: &Turn) -> Option<Spot> {
        self.sync(net, fonts);
        if self.far_other(net, fonts, t) {
            return None;
        }
        if t.down {
            self.other_down(net, fonts, t.x, t.y);
        } else {
            self.other_up(net, fonts, t.x, t.y);
        }
        let id = t.ask?;
        self.sync(net, fonts);
        let node = self.at(t.x, t.y);
        // With Shift the menu opens whatever the page would do, and the page hears nothing of it.
        if t.mods & SHIFT == 0 && !self.send(net, fonts, "contextmenu", node, (t.x, t.y), "") {
            return None;
        }
        Some(Spot { id, ..self.spot(net, fonts, t.x, t.y) })
    }

    fn other_down(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) {
        self.repaint |= self.input.popup.take().is_some();
        self.close_picker(net, fonts);
        let node = self.at(x, y);
        self.input.other = node.and_then(|n| self.element_of(n));
        self.set_ui(|ui| ui.hover = node);
        if !self.send(net, fonts, "otherdown", node, (x, y), "1") {
            return;
        }
        let goal = self.takes_focus(node);
        self.focus_in(net, fonts, goal, false, node.map_or(crate::dom::Dom::ROOT, |n| self.dom.top(n)));
        self.sync(net, fonts);
        // What is selected stays so if the press is in it; anywhere else it is as with the main button.
        if goal.is_none_or(|g| !matches!(self.dom.tag(g), "input" | "textarea" | "select" | "button")) {
            let mods = std::mem::take(&mut self.input.mods);
            self.pick_press(net, fonts, x, y, 1);
            (self.input.mods, self.input.picking, self.input.within) = (mods, None, false);
        }
        let Some(f) = self.field().filter(|&f| Some(f) == goal && self.dom.holds(f, node)) else { return };
        let text = self.shown(f);
        if let Some(at) = self.caret_near(f, &text, x, y, fonts) {
            let old = self.caret();
            let (lo, hi) = (old.1.min(old.2), old.1.max(old.2));
            if lo == hi || at < lo || at > hi {
                self.set_ui(|ui| (ui.caret, ui.anchor) = (at, at));
                self.tell_caret(net, fonts, old);
            }
        }
    }

    fn other_up(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) {
        let node = self.at(x, y);
        let pressed = self.input.other.take();
        self.send(net, fonts, "otherup", node, (x, y), "1");
        let mut on = node.filter(|&n| n < self.dom.nodes.len()).and_then(|n| self.element_of(n));
        while let Some(n) = on {
            if self.dom.holds(n, pressed) {
                break;
            }
            on = self.dom.up(n);
        }
        if let (Some(n), Some(_)) = (on, pressed) {
            self.send(net, fonts, "auxclick", Some(n), (x, y), "1");
        }
    }

    /// The key for the menu went down or up, whichever asks for it: the page hears of the key, and then
    /// of the menu. Answers what is at the place in hand if the menu of the window is to open.
    pub fn menu_key(&mut self, net: &mut Net, fonts: &mut Fonts, name: &str, mods: u32, down: bool, id: u64) -> Option<Spot> {
        self.input.mods = mods;
        // An open list or picker has the keys.
        if self.input.popup.is_some() || self.input.picker.is_some() {
            self.key(net, fonts, name, "", mods, down);
            return None;
        }
        if self.far_menu_key(name, mods, down, id) {
            return None;
        }
        if !self.send(net, fonts, if down { "keydown" } else { "keyup" }, None, (0.0, 0.0), name) {
            return None;
        }
        self.sync(net, fonts);
        let (node, at) = self.in_hand(fonts);
        if !self.send(net, fonts, "contextmenu", node, at, "key") {
            return None;
        }
        self.sync(net, fonts);
        // The menu has the keys from now on, so the page is not told of the letting go of what was held.
        self.input.mods = 0;
        let node = node.filter(|&n| n < self.dom.nodes.len());
        Some(Spot { id, at: Some(at), ..self.spot_of(net, fonts, node) })
    }

    /// Where a menu opens that a key asked for, and what it is about: the caret or what is selected, or the
    /// element that has the focus, or else the corner of what shows of the page.
    fn in_hand(&mut self, fonts: &mut Fonts) -> (Option<NodeId>, (f32, f32)) {
        let (scroll, vw, vh) = self.view;
        let focus = self.dom.ui.focus.filter(|&n| n < self.dom.nodes.len() && self.dom.element(n).is_some());
        let mut found = None;
        if let Some(n) = focus {
            let doc = self.dom.top(n);
            let root = self.laid(doc).map(|l| l.0);
            let field = root.and_then(|r| layout::box_of(r, n)?.field.as_deref());
            let at = match field {
                Some(f) => Some(f.selected.first().map_or((f.caret.0, f.caret.1 + f.caret.2 - 1.0), |r| (r.0, r.3 - 1.0))),
                None => root.and_then(|r| layout::rect_of(r, &self.dom, n)).map(|[r, _]| ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0)),
            };
            found = at.and_then(|p| self.corner(doc).map(|c| (p.0 + c.0, p.1 + c.1)));
        } else if let Some(r) = self.range() {
            let from = r.ends(&self.dom).0;
            let doc = self.dom.top(from.node);
            let caret = self.laid(doc).and_then(|l| crate::select::caret(l.0, &self.dom, from, fonts));
            found = caret.and_then(|(x, _, bottom)| self.corner(doc).map(|c| (x + c.0, bottom - 1.0 + c.1)));
        }
        let (x, y) = found.unwrap_or((1.0, scroll + 1.0));
        let at = (x.clamp(0.0, (vw - 1.0).max(0.0)), y.clamp(scroll, scroll + (vh - 1.0).max(0.0)));
        (focus.or_else(|| self.at(at.0, at.1)), at)
    }

    /// What is at a point of the page.
    pub fn spot(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) -> Spot {
        self.sync(net, fonts);
        let node = self.at(x, y).filter(|&n| n < self.dom.nodes.len());
        self.spot_of(net, fonts, node)
    }

    fn spot_of(&mut self, net: &mut Net, fonts: &mut Fonts, node: Option<NodeId>) -> Spot {
        let doc = node.map_or(Dom::ROOT, |n| self.dom.top(n));
        let frame = self.dom.frames.get(&doc).copied();
        let home = if frame.is_some() { self.dom.addresses.get(&doc).cloned() } else { Some(self.url.clone()) };
        let from = home.clone().unwrap_or_else(|| self.url.clone());
        let on = node.and_then(|n| self.element_of(n));
        // The link, and the name it gives to what is fetched from it.
        let link = node.and_then(|n| self.link_of(n));
        let named = node.and_then(|n| self.dom.closest(n, "a")).and_then(|a| self.dom.element(a)?.attr("download")).unwrap_or("").to_string();
        let goes = link.as_ref().is_some_and(|u| may(u, &from));
        let named = if link.as_ref().is_some_and(|u| crate::downloads::allowed(&from, u)) { named } else { String::new() };
        // The picture: of an address, or drawn by a script.
        let (mut picture, mut drawn) = (None, false);
        let mut pictured = None;
        if let Some(n) = on {
            if self.dom.tag(n) == "canvas" {
                drawn = crate::canvas::image(n as u64).is_some();
                pictured = drawn.then_some((n, None));
            } else if self.dom.tag(n) != "video" && self.images.contains_key(&n) {
                let src = crate::loads::image_source(&self.dom, n).map(|s| s.0);
                picture = src.and_then(|s| crate::loads::base_of(&self.dom, n, &self.url).join(&s).ok()).filter(|u| may(u, &from));
                pictured = Some((n, picture.clone()));
                drawn = picture.is_none();
            }
        }
        let field = self.field().filter(|&f| self.dom.holds(f, node));
        let secret = field.and_then(|f| self.dom.element(f)).is_some_and(|e| e.tag == "input" && forms::input_type(e) == "password");
        let editable = match field {
            Some(_) => Editable { picked: self.editable().picked && !secret, ..self.editable() },
            None if self.editing().is_some_and(|h| self.dom.holds(h, node)) => self.editable(),
            None => Editable { field: false, picked: self.range().is_some() },
        };
        let slip = if editable.field { self.slip_here() } else { None };
        let text = match field {
            _ if !editable.picked => String::new(),
            Some(f) => {
                let (_, a, b) = self.caret();
                forms::raw(&self.dom, f).chars().skip(a.min(b)).take(a.abs_diff(b)).collect()
            }
            None => self.picked_text(net, fonts),
        };
        self.input.place = Place { link: link.clone().filter(|_| goes).map(|u| (u, named)), picture: pictured, home, frame };
        Spot {
            id: 0,
            at: None,
            link,
            goes,
            picture,
            drawn,
            editable,
            slip,
            text: text.trim().chars().take(MOST).collect(),
            framed: frame.is_some(),
            frame: frame.and(self.input.place.home.as_ref()).and_then(openable),
        }
    }

    /// The pixels of the picture that a menu was last opened at.
    fn pixels(&self, n: NodeId) -> Option<Vec<u8>> {
        let i = match self.images.get(&n) {
            Some(i) => i.clone(),
            None => crate::canvas::image(n as u64)?,
        };
        crate::clip::png_of(i.w, i.h, &i.rgba)
    }

    /// Copy the picture that a menu was last opened at.
    pub fn copy_picture(&mut self) {
        let Some(n) = self.input.place.picture.as_ref().map(|p| p.0) else { return };
        if let Some(png) = self.pixels(n) {
            self.put_clip(crate::clip::Clip { png: Some(png), ..Default::default() });
        }
    }

    /// Load the frame that a menu was last opened in afresh. False if it was opened in the page itself.
    pub fn reload_frame(&mut self, net: &mut Net, fonts: &mut Fonts) -> bool {
        let Some(el) = self.input.place.frame.filter(|&el| el < self.dom.nodes.len() && self.dom.element(el).is_some()) else { return false };
        // The document is asked for by what comes next in the page's own time; its server is asked afresh.
        net.again = true;
        self.send(net, fonts, "reframe", Some(el), (0.0, 0.0), "");
        let (scroll, vw, vh) = self.view;
        self.repaint |= self.pump(net, fonts, scroll, vw, vh).0;
        net.again = false;
        true
    }

    /// Get what is to be kept. What a server has to be asked for is fetched aside: the page does not wait for it.
    pub fn save(&mut self, net: &Net, want: Want, tell: Tell) {
        let home = self.input.place.home.clone().unwrap_or_else(|| self.url.clone());
        let client = crate::service::here();
        let (url, name, mut with) = match want {
            Want::Link => match self.input.place.link.clone() {
                // As if it were gone to from the page.
                Some((url, name)) => (url, name, Net { sender: Some(home), top: net.top.clone(), ..Net::default() }),
                None => return tell(Err("there is no link there any more".into())),
            },
            Want::Picture => match self.input.place.picture.clone() {
                Some((_, Some(url))) => (url, String::new(), Net { page: Some(home), top: net.top.clone(), opaque: net.opaque, refer: net.refer, client, dest: "image", ..Net::default() }),
                Some((n, None)) => return tell(self.pixels(n).map(|bytes| Got { name: "image.png".into(), bytes, from: home, job: None }).ok_or("there is no picture there any more".into())),
                None => return tell(Err("there is no picture there any more".into())),
            },
            // What a form was sent for is not asked for again, nor is there anyone to ask for a page of the browser's own.
            Want::Page if self.posted || !matches!(self.url.scheme(), "http" | "https" | "file" | "data" | "blob") => {
                let mut html = String::new();
                crate::js::serialize(&self.dom, Dom::ROOT, false, &mut html);
                let name = crate::downloads::name_for(&self.url, &[], "text/html");
                return tell(Ok(Got { name, bytes: html.into_bytes(), from: self.url.clone(), job: None }));
            }
            Want::Page => (self.url.clone(), String::new(), Net::default()),
        };
        let book = crate::downloads::book();
        let fetch = move || {
            let got = crate::downloads::get(&book, &mut with, &url, &name, want == Want::Page);
            tell(got.map(|(name, r, job)| Got { name, bytes: r.bytes, from: r.url, job }));
        };
        if let Err(e) = std::thread::Builder::new().name("saving".into()).stack_size(8 << 20).spawn(fetch) {
            eprintln!("error: nothing was saved: {e}");
        }
    }
}

#[cfg(test)]
#[path = "aside_tests.rs"]
mod tests;
