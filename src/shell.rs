//! The browser window: tab strip, toolbar, address bar, scrolling, navigation.
//!
//! The look: an ink-dark tab strip over a warm paper toolbar, with a single ember
//! accent that marks the active tab and keyboard focus.

use crate::css::Color;
use crate::font::Fonts;
use crate::net::Net;
use crate::page::Page;
use crate::paint::Canvas;
use std::num::NonZeroU32;
use std::rc::Rc;
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowId};

// Chrome metrics, in logical pixels (multiplied by the display scale when drawn).
const TABS_H: f32 = 38.0;
const TOOL_H: f32 = 44.0;
const TAB_MAX: f32 = 236.0;
const TAB_LEFT: f32 = 8.0;

const INK: Color = Color { r: 21, g: 23, b: 32, a: 255 };
const INK_HOVER: Color = Color { r: 40, g: 43, b: 58, a: 255 };
const INK_TEXT: Color = Color { r: 172, g: 177, b: 192, a: 255 };
const PAPER: Color = Color { r: 248, g: 247, b: 243, a: 255 };
const PAPER_HOVER: Color = Color { r: 232, g: 230, b: 223, a: 255 };
const FIELD: Color = Color { r: 235, g: 233, b: 227, a: 255 };
const RULE: Color = Color { r: 221, g: 218, b: 210, a: 255 };
const EMBER: Color = Color { r: 255, g: 107, b: 53, a: 255 };
const EMBER_TINT: Color = Color { r: 255, g: 223, b: 207, a: 255 };
const TEXT: Color = Color { r: 27, g: 29, b: 38, a: 255 };
const MUTED: Color = Color { r: 124, g: 125, b: 132, a: 255 };
const FAINT: Color = Color { r: 186, g: 185, b: 180, a: 255 };

const START_PAGE: &str = "<!DOCTYPE html><title>New Tab</title>\
<body style='font-family:sans-serif;margin:0;background:#f8f7f3;color:#1b1d26'>\
<div style='margin:14% auto 0;width:560px;text-align:center'>\
<div style='width:44px;height:6px;background:#ff6b35;margin:0 auto 22px'></div>\
<h1 style='font-size:46px;margin:0;font-weight:bold;letter-spacing:-1px'>browser</h1>\
<p style='color:#7c7d84;margin:10px 0 34px'>A web browser engine written from scratch in Rust.</p>\
<table style='margin:0 auto;border-spacing:0;font-size:14px;color:#55565e;text-align:left'>\
<tr><td style='padding:5px 18px 5px 0'><b>Ctrl+L</b></td><td>Type an address or a search</td></tr>\
<tr><td style='padding:5px 18px 5px 0'><b>Ctrl+T</b> / <b>Ctrl+W</b></td><td>Open or close a tab</td></tr>\
<tr><td style='padding:5px 18px 5px 0'><b>Alt+Left</b> / <b>Alt+Right</b></td><td>Back and forward</td></tr>\
<tr><td style='padding:5px 18px 5px 0'><b>F5</b></td><td>Reload</td></tr>\
</table></div>";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    None,
    Tab(usize),
    TabClose(usize),
    NewTab,
    Back,
    Forward,
    Reload,
    Address,
    Page,
}

/// A page on its way: a worker thread is fetching it and what it links to.
struct Loading {
    rx: std::sync::mpsc::Receiver<std::collections::HashMap<String, crate::net::Resource>>,
    url: Url,
    push: bool,
    since: std::time::Instant,
}

struct Tab {
    loading: Option<Loading>,
    page: Option<Page>,
    scroll: f32,
    history: Vec<Url>,
    hist_pos: usize,
}

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fonts: Fonts,
    net: Net,
    tabs: Vec<Tab>,
    active: usize,
    canvas: Canvas,
    initial: Url,
    size: (u32, u32),
    address: String,
    editing: bool,
    /// The whole address is selected: the next key replaces it.
    selected: bool,
    mods: ModifiersState,
    cursor: (f32, f32),
    hover: Hit,
    status: Option<String>,
    scale: f32,
    ui_font: usize,
    ui_bold: usize,
}

// ---------------------------------------------------------------- drawing helpers

fn rrect(c: &mut Canvas, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, col: Color) {
    let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
    c.fill_rect(x0 + r, y0, x1 - r, y1, col);
    c.fill_rect(x0, y0 + r, x0 + r, y1 - r, col);
    c.fill_rect(x1 - r, y0 + r, x1, y1 - r, col);
    for (cx, cy) in [(x0 + r, y0 + r), (x1 - r, y0 + r), (x0 + r, y1 - r), (x1 - r, y1 - r)] {
        c.fill_circle(cx, cy, r, col);
    }
}

/// A rectangle with only its top corners rounded: the shape of a tab.
fn tab_shape(c: &mut Canvas, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, col: Color) {
    c.fill_rect(x0 + r, y0, x1 - r, y1, col);
    c.fill_rect(x0, y0 + r, x0 + r, y1, col);
    c.fill_rect(x1 - r, y0 + r, x1, y1, col);
    c.fill_circle(x0 + r, y0 + r, r, col);
    c.fill_circle(x1 - r, y0 + r, r, col);
}

fn line(c: &mut Canvas, a: (f32, f32), b: (f32, f32), w: f32, col: Color) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let (nx, ny) = (-dy / len * w / 2.0, dx / len * w / 2.0);
    c.fill_poly(&[(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)], col);
    c.fill_circle(a.0, a.1, w / 2.0, col);
    c.fill_circle(b.0, b.1, w / 2.0, col);
}

fn arc(c: &mut Canvas, cx: f32, cy: f32, r: f32, from: f32, to: f32, w: f32, col: Color) {
    let steps = 18;
    let mut prev = (cx + r * from.to_radians().cos(), cy + r * from.to_radians().sin());
    for i in 1..=steps {
        let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
        let p = (cx + r * a.cos(), cy + r * a.sin());
        line(c, prev, p, w, col);
        prev = p;
    }
}

fn chevron(c: &mut Canvas, cx: f32, cy: f32, s: f32, dir: f32, col: Color) {
    let w = 1.9 * s;
    line(c, (cx + 3.0 * s * dir, cy - 6.0 * s), (cx - 3.0 * s * dir, cy), w, col);
    line(c, (cx - 3.0 * s * dir, cy), (cx + 3.0 * s * dir, cy + 6.0 * s), w, col);
}

fn reload_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let r = 6.5 * s;
    arc(c, cx, cy, r, -50.0, 250.0, 1.8 * s, col);
    // Arrow head at the open end of the arc.
    let a = (-50.0f32).to_radians();
    let (ex, ey) = (cx + r * a.cos(), cy + r * a.sin());
    c.fill_poly(&[(ex + 3.4 * s, ey - 4.6 * s), (ex + 3.6 * s, ey + 2.4 * s), (ex - 3.2 * s, ey + 0.6 * s)], col);
}

fn lock_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    arc(c, cx, cy - 1.5 * s, 3.1 * s, 180.0, 360.0, 1.5 * s, col);
    rrect(c, cx - 4.6 * s, cy - 1.2 * s, cx + 4.6 * s, cy + 5.6 * s, 1.6 * s, col);
}

fn cross(c: &mut Canvas, cx: f32, cy: f32, r: f32, w: f32, col: Color) {
    line(c, (cx - r, cy - r), (cx + r, cy + r), w, col);
    line(c, (cx - r, cy + r), (cx + r, cy - r), w, col);
}

/// A colour for a site, picked from its host name, for the tab's badge.
fn site_color(host: &str) -> Color {
    const PALETTE: [(u8, u8, u8); 8] = [(255, 107, 53), (46, 134, 171), (87, 117, 144), (67, 170, 139), (144, 103, 198), (219, 84, 97), (232, 170, 20), (61, 90, 128)];
    let h = host.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let (r, g, b) = PALETTE[(h % 8) as usize];
    Color { r, g, b, a: 255 }
}

impl App {
    fn chrome(&self) -> f32 {
        ((TABS_H + TOOL_H) * self.scale).round()
    }

    fn viewport(&self) -> (f32, f32) {
        (self.canvas.w as f32, (self.canvas.h as f32 - self.chrome()).max(1.0))
    }

    fn tab(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn tab_width(&self) -> f32 {
        let s = self.scale;
        let room = self.canvas.w as f32 - (TAB_LEFT + 48.0) * s;
        (room / self.tabs.len().max(1) as f32).min(TAB_MAX * s).max(40.0 * s)
    }

    /// Centres of the three toolbar buttons and their radius.
    fn buttons(&self) -> ([f32; 3], f32, f32) {
        let s = self.scale;
        ([26.0 * s, 62.0 * s, 98.0 * s], (TABS_H + TOOL_H / 2.0) * s, 15.0 * s)
    }

    /// The address field: x0, y0, x1, y1.
    fn field(&self) -> (f32, f32, f32, f32) {
        let s = self.scale;
        (124.0 * s, (TABS_H + 7.0) * s, self.canvas.w as f32 - 14.0 * s, (TABS_H + TOOL_H - 7.0) * s)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        let s = self.scale;
        if y >= self.chrome() {
            return Hit::Page;
        }
        if y < TABS_H * s {
            let tw = self.tab_width();
            let rel = x - TAB_LEFT * s;
            if rel >= 0.0 {
                let i = (rel / tw) as usize;
                if i < self.tabs.len() {
                    let right = TAB_LEFT * s + (i + 1) as f32 * tw;
                    return if x > right - 26.0 * s && (self.tabs.len() > 1 || i != 0) && tw > 70.0 * s { Hit::TabClose(i) } else { Hit::Tab(i) };
                }
                let plus = TAB_LEFT * s + self.tabs.len() as f32 * tw + 20.0 * s;
                if (x - plus).abs() < 14.0 * s {
                    return Hit::NewTab;
                }
            }
            return Hit::None;
        }
        let (xs, cy, r) = self.buttons();
        for (i, h) in [Hit::Back, Hit::Forward, Hit::Reload].into_iter().enumerate() {
            if (x - xs[i]).abs() <= r && (y - cy).abs() <= r {
                return h;
            }
        }
        let f = self.field();
        if x >= f.0 && x <= f.2 && y >= f.1 && y <= f.3 { Hit::Address } else { Hit::None }
    }

    fn sync_address(&mut self) {
        let url = self.tabs[self.active].page.as_ref().map(|p| p.url.clone());
        self.address = match url {
            Some(u) if u.as_str() != "about:blank" => u.to_string(),
            _ => String::new(),
        };
        self.editing = false;
        self.selected = false;
        let title = self.tabs[self.active].page.as_ref().map(|p| p.title.clone()).unwrap_or_default();
        if let Some(w) = &self.window {
            w.set_title(&if title.is_empty() { "browser".to_string() } else { format!("{title} - browser") });
        }
    }

    /// Go to a URL. In a window the network work happens on a worker thread while the window
    /// stays responsive and shows progress; `finish_load` then builds the page.
    fn load(&mut self, url: Url, push: bool) {
        if self.window.is_some() && matches!(url.scheme(), "http" | "https") {
            let (tx, rx) = std::sync::mpsc::channel();
            let target = url.clone();
            std::thread::spawn(move || {
                let _ = tx.send(crate::net::prefetch(&target));
            });
            self.address = url.to_string();
            self.editing = false;
            self.selected = false;
            self.tab().loading = Some(Loading { rx, url, push, since: std::time::Instant::now() });
            self.redraw();
            return;
        }
        self.tab().loading = None;
        let active = self.active;
        self.finish_load(active, url, push);
    }

    fn finish_load(&mut self, index: usize, url: Url, push: bool) {
        let (vw, vh) = self.viewport();
        let page = if url.as_str() == "about:blank" {
            Page::from_html(&url, START_PAGE, &mut self.net, &mut self.fonts, vw, vh)
        } else if self.window.is_some() {
            // In a window the page's scripts stay alive.
            Page::load_live(&url, &mut self.net, &mut self.fonts, vw, vh)
        } else {
            Page::load(&url, &mut self.net, &mut self.fonts, vw, vh)
        };
        self.net.warm.clear();
        let tab = &mut self.tabs[index];
        if push {
            tab.history.truncate(tab.hist_pos + 1);
            if tab.history.last() != Some(&page.url) {
                tab.history.push(page.url.clone());
            }
            tab.hist_pos = tab.history.len() - 1;
        }
        tab.scroll = 0.0;
        tab.page = Some(page);
        if index == self.active {
            self.status = None;
            self.sync_address();
        }
        self.redraw();
    }

    /// Send an input event to the active page's scripts. Returns whether the default action should go ahead.
    fn page_input(&mut self, kind: &str, at: Option<(f32, f32)>, detail: &str) -> bool {
        let (vw, vh) = self.viewport();
        let tab = &mut self.tabs[self.active];
        let Some(page) = tab.page.as_mut().filter(|p| p.is_live()) else { return true };
        let (go, dirty) = page.input(&mut self.net, &mut self.fonts, kind, at, detail, vw, vh);
        if dirty {
            page.layout(&mut self.net, &mut self.fonts, vw, vh);
            self.redraw();
        }
        go
    }

    /// Carry out what the active page's scripts asked of the window: scrolling and navigation.
    fn page_requests(&mut self) {
        let max = self.max_scroll();
        let tab = &mut self.tabs[self.active];
        let Some(page) = tab.page.as_mut() else { return };
        if let Some(y) = page.pending_scroll.take() {
            tab.scroll = y.clamp(0.0, max);
            self.redraw();
        }
        let tab = &mut self.tabs[self.active];
        if let Some(page) = tab.page.as_mut().filter(|p| p.url_changed) {
            // history.pushState: a new entry for the same document.
            page.url_changed = false;
            let url = page.url.clone();
            if tab.history.get(tab.hist_pos) != Some(&url) {
                tab.history.truncate(tab.hist_pos + 1);
                tab.history.push(url);
                tab.hist_pos = tab.history.len() - 1;
            }
            if !self.editing {
                self.sync_address();
            }
            self.redraw();
        }
        let tab = &mut self.tabs[self.active];
        if let Some(d) = tab.page.as_mut().and_then(|p| p.pending_history.take()) {
            self.go(d as isize);
            return;
        }
        let tab = &mut self.tabs[self.active];
        if let Some(u) = tab.page.as_mut().and_then(|p| p.pending_nav.take()) {
            self.load(u, true);
        }
    }

    fn go(&mut self, delta: isize) {
        let tab = self.tab();
        let target = tab.hist_pos as isize + delta;
        if target >= 0 && (target as usize) < tab.history.len() {
            tab.hist_pos = target as usize;
            let url = tab.history[tab.hist_pos].clone();
            self.load(url, false);
        }
    }

    fn reload(&mut self) {
        if let Some(u) = self.tabs[self.active].page.as_ref().map(|p| p.url.clone()) {
            self.load(u, false);
        }
    }

    fn new_tab(&mut self) {
        self.tabs.push(Tab { loading: None, page: None, scroll: 0.0, history: Vec::new(), hist_pos: 0 });
        self.active = self.tabs.len() - 1;
        self.load(Url::parse("about:blank").unwrap(), true);
        self.focus_address();
    }

    fn close_tab(&mut self, i: usize, el: &ActiveEventLoop) {
        if self.tabs.len() == 1 {
            el.exit();
            return;
        }
        self.tabs.remove(i);
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.sync_address();
        self.redraw();
    }

    fn switch_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
            self.sync_address();
            self.redraw();
        }
    }

    fn focus_address(&mut self) {
        self.editing = true;
        self.selected = !self.address.is_empty();
        self.redraw();
    }

    fn max_scroll(&self) -> f32 {
        let vh = self.viewport().1;
        self.tabs[self.active].page.as_ref().map(|p| (p.height - vh).max(0.0)).unwrap_or(0.0)
    }

    fn scroll_by(&mut self, dy: f32) {
        let max = self.max_scroll();
        let tab = self.tab();
        let s = (tab.scroll + dy).clamp(0.0, max);
        if s != tab.scroll {
            tab.scroll = s;
            self.redraw();
        }
    }

    fn submit_address(&mut self) {
        let text = self.address.trim().to_string();
        if text.is_empty() {
            return;
        }
        let url = if text.contains(' ') || (!text.contains('.') && !text.contains(':') && !text.contains('/')) {
            let q: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
            Url::parse(&format!("https://html.duckduckgo.com/html/?q={q}")).unwrap()
        } else {
            crate::to_url(&text)
        };
        self.load(url, true);
    }

    fn draw(&mut self) {
        let Some(window) = self.window.clone() else { return };
        let size = window.inner_size();
        let (w, h) = (size.width.max(1), size.height.max(1));
        self.render(w, h);
        let Some(surface) = &mut self.surface else { return };
        if surface.resize(NonZeroU32::new(w).unwrap(), NonZeroU32::new(h).unwrap()).is_err() {
            return;
        }
        if let Ok(mut buf) = surface.buffer_mut() {
            if buf.len() == self.canvas.px.len() {
                buf.copy_from_slice(&self.canvas.px);
            }
            let _ = buf.present();
        }
    }

    /// Draw the whole window (chrome and page) into the canvas.
    fn render(&mut self, w: u32, h: u32) {
        if self.canvas.w != w as usize || self.canvas.h != h as usize {
            self.canvas = Canvas::new(w as usize, h as usize);
        }
        let s = self.scale;
        let top = self.chrome();
        let (vw, vh) = (w as f32, (h as f32 - top).max(1.0));

        // Page.
        let active = self.active;
        let tab = &mut self.tabs[active];
        if let Some(page) = &mut tab.page {
            page.layout(&mut self.net, &mut self.fonts, vw, vh);
            let scroll = tab.scroll.clamp(0.0, (page.height - vh).max(0.0));
            tab.scroll = scroll;
            page.paint(&mut self.canvas, &mut self.fonts, top, scroll);
            if page.height > vh + 1.0 {
                let th = (vh * vh / page.height).max(28.0 * s);
                let ty = top + (vh - th) * scroll / (page.height - vh);
                rrect(&mut self.canvas, vw - 10.0 * s, ty + 3.0 * s, vw - 4.0 * s, ty + th - 3.0 * s, 3.0 * s, Color { r: 60, g: 62, b: 72, a: 255 });
            }
        } else {
            self.canvas.fill_rect(0.0, top, vw, h as f32, PAPER);
        }

        // Status bubble for the hovered link.
        if let Some(status) = self.status.clone() {
            let size_px = 12.0 * s;
            let tw = self.fonts.measure(self.ui_font, size_px, &status).min(vw * 0.6);
            let (bx1, by0) = (tw + 22.0 * s, h as f32 - 24.0 * s);
            let c = &mut self.canvas;
            tab_shape(c, -10.0 * s, by0, bx1, h as f32, 7.0 * s, INK);
            let old = c.set_clip(0.0, by0, bx1 - 8.0 * s, h as f32);
            c.text(&mut self.fonts, self.ui_font, size_px, 10.0 * s, h as f32 - 8.0 * s, &status, Color::rgb(232, 233, 238), 0.0);
            c.restore_clip(old);
        }

        // Tab strip.
        let tabs_h = TABS_H * s;
        let tw = self.tab_width();
        self.canvas.fill_rect(0.0, 0.0, vw, tabs_h, INK);
        for i in 0..self.tabs.len() {
            let (x0, x1) = (TAB_LEFT * s + i as f32 * tw, TAB_LEFT * s + (i + 1) as f32 * tw);
            let is_active = i == self.active;
            let hovered = matches!(self.hover, Hit::Tab(j) | Hit::TabClose(j) if j == i);
            let (title, host) = match &self.tabs[i].page {
                Some(p) => {
                    let host = p.url.host_str().unwrap_or("").trim_start_matches("www.").to_string();
                    let title = if !p.title.is_empty() { p.title.clone() } else if !host.is_empty() { host.clone() } else { "New Tab".to_string() };
                    (title, host)
                }
                None => ("New Tab".to_string(), String::new()),
            };
            let c = &mut self.canvas;
            if is_active {
                tab_shape(c, x0, 6.0 * s, x1, tabs_h, 9.0 * s, PAPER);
                // The ember cap: the one piece of colour in the chrome.
                rrect(c, x0 + 12.0 * s, 6.0 * s, x1 - 12.0 * s, 8.5 * s, 1.25 * s, EMBER);
            } else if hovered {
                rrect(c, x0 + 2.0 * s, 8.0 * s, x1 - 2.0 * s, tabs_h - 4.0 * s, 7.0 * s, INK_HOVER);
            } else if i + 1 != self.active && i + 1 < self.tabs.len() {
                c.fill_rect(x1 - 0.5 * s, 14.0 * s, x1 + 0.5 * s, tabs_h - 10.0 * s, INK_HOVER);
            }
            let cy = (6.0 * s + tabs_h) / 2.0 + 1.0 * s;
            // Site badge: a rounded square in the site's colour with its initial.
            let badge = if host.is_empty() { if is_active { FAINT } else { INK_HOVER } } else { site_color(&host) };
            rrect(c, x0 + 12.0 * s, cy - 8.0 * s, x0 + 28.0 * s, cy + 8.0 * s, 4.5 * s, badge);
            if let Some(ch) = host.chars().next() {
                let letter = ch.to_uppercase().to_string();
                let lw = self.fonts.measure(self.ui_bold, 11.0 * s, &letter);
                c.text(&mut self.fonts, self.ui_bold, 11.0 * s, x0 + 20.0 * s - lw / 2.0, cy + 4.0 * s, &letter, Color::WHITE, 0.0);
            }
            let closable = tw > 70.0 * s && (self.tabs.len() > 1 || i != 0);
            let text_end = if closable { x1 - 28.0 * s } else { x1 - 10.0 * s };
            let old = c.set_clip(x0 + 36.0 * s, 0.0, text_end, tabs_h);
            c.text(&mut self.fonts, self.ui_font, 12.5 * s, x0 + 36.0 * s, cy + 4.5 * s, &title, if is_active { TEXT } else { INK_TEXT }, 0.0);
            c.restore_clip(old);
            if closable && (is_active || hovered) {
                let (bx, on) = (x1 - 15.0 * s, self.hover == Hit::TabClose(i));
                if on {
                    c.fill_circle(bx, cy, 9.0 * s, if is_active { PAPER_HOVER } else { INK });
                }
                cross(c, bx, cy, 3.4 * s, 1.5 * s, if is_active { MUTED } else { INK_TEXT });
            }
        }
        {
            let c = &mut self.canvas;
            let px = TAB_LEFT * s + self.tabs.len() as f32 * tw + 20.0 * s;
            let cy = (6.0 * s + tabs_h) / 2.0 + 1.0 * s;
            if self.hover == Hit::NewTab {
                c.fill_circle(px, cy, 13.0 * s, INK_HOVER);
            }
            line(c, (px - 5.0 * s, cy), (px + 5.0 * s, cy), 1.7 * s, INK_TEXT);
            line(c, (px, cy - 5.0 * s), (px, cy + 5.0 * s), 1.7 * s, INK_TEXT);
        }

        // Toolbar.
        let (can_back, can_fwd) = {
            let t = &self.tabs[self.active];
            (t.hist_pos > 0, t.hist_pos + 1 < t.history.len())
        };
        let (xs, cy, r) = self.buttons();
        let (fx0, fy0, fx1, fy1) = self.field();
        let hover = self.hover;
        let c = &mut self.canvas;
        c.fill_rect(0.0, tabs_h, vw, top, PAPER);
        c.fill_rect(0.0, top - 1.0, vw, top, RULE);
        for (i, (hit, enabled)) in [(Hit::Back, can_back), (Hit::Forward, can_fwd), (Hit::Reload, true)].into_iter().enumerate() {
            if hover == hit && enabled {
                c.fill_circle(xs[i], cy, r, PAPER_HOVER);
            }
            let col = if enabled { TEXT } else { FAINT };
            match hit {
                Hit::Back => chevron(c, xs[i] - 1.0 * s, cy, s, 1.0, col),
                Hit::Forward => chevron(c, xs[i] + 1.0 * s, cy, s, -1.0, col),
                _ => reload_icon(c, xs[i], cy, s, col),
            }
        }
        // Address field: a pill that lifts to white with an ember ring when focused.
        let radius = (fy1 - fy0) / 2.0;
        if self.editing {
            rrect(c, fx0 - 2.0 * s, fy0 - 2.0 * s, fx1 + 2.0 * s, fy1 + 2.0 * s, radius + 2.0 * s, EMBER);
            rrect(c, fx0, fy0, fx1, fy1, radius, Color::WHITE);
        } else {
            rrect(c, fx0, fy0, fx1, fy1, radius, if hover == Hit::Address { PAPER_HOVER } else { FIELD });
        }
        let size_px = 13.5 * s;
        let base = (fy0 + fy1) / 2.0 + size_px * 0.36;
        let tx = fx0 + 34.0 * s;
        let icon_x = fx0 + 18.0 * s;
        let mid = (fy0 + fy1) / 2.0;
        let old = c.set_clip(fx0, fy0, fx1 - 14.0 * s, fy1);
        if self.editing {
            c.fill_circle(icon_x, mid - 1.0 * s, 4.6 * s, MUTED);
            c.fill_circle(icon_x, mid - 1.0 * s, 3.0 * s, Color::WHITE);
            line(c, (icon_x + 3.4 * s, mid + 2.4 * s), (icon_x + 6.4 * s, mid + 5.4 * s), 1.7 * s, MUTED);
            let width = self.fonts.measure(self.ui_font, size_px, &self.address);
            if self.selected && !self.address.is_empty() {
                c.fill_rect(tx - 2.0 * s, fy0 + 5.0 * s, tx + width + 2.0 * s, fy1 - 5.0 * s, EMBER_TINT);
            }
            c.text(&mut self.fonts, self.ui_font, size_px, tx, base, &self.address, TEXT, 0.0);
            if !self.selected {
                c.fill_rect(tx + width + 1.0, fy0 + 6.0 * s, tx + width + 1.0 + (1.5 * s).max(1.0), fy1 - 6.0 * s, EMBER);
            }
        } else if self.address.is_empty() {
            c.fill_circle(icon_x, mid - 1.0 * s, 4.6 * s, MUTED);
            c.fill_circle(icon_x, mid - 1.0 * s, 3.0 * s, FIELD);
            line(c, (icon_x + 3.4 * s, mid + 2.4 * s), (icon_x + 6.4 * s, mid + 5.4 * s), 1.7 * s, MUTED);
            c.text(&mut self.fonts, self.ui_font, size_px, tx, base, "Search or enter address", MUTED, 0.0);
        } else {
            // Familiar URL display: the site name in full ink, the rest receding.
            let parsed = Url::parse(&self.address).ok();
            let secure = parsed.as_ref().is_some_and(|u| u.scheme() == "https");
            if secure {
                lock_icon(c, icon_x, mid - 1.0 * s, s, MUTED);
            } else {
                c.fill_circle(icon_x, mid, 5.6 * s, MUTED);
                c.fill_rect(icon_x - 0.8 * s, mid - 0.6 * s, icon_x + 0.8 * s, mid + 3.2 * s, FIELD);
                c.fill_circle(icon_x, mid - 2.6 * s, 0.95 * s, FIELD);
            }
            let host = parsed.as_ref().and_then(|u| u.host_str()).unwrap_or("").to_string();
            let display = self.address.trim_start_matches("https://").trim_start_matches("http://").to_string();
            if !host.is_empty() && display.starts_with(&host) {
                let hw = self.fonts.measure(self.ui_font, size_px, &host);
                c.text(&mut self.fonts, self.ui_font, size_px, tx, base, &host, TEXT, 0.0);
                c.text(&mut self.fonts, self.ui_font, size_px, tx + hw, base, display[host.len()..].trim_end_matches('/'), MUTED, 0.0);
            } else {
                c.text(&mut self.fonts, self.ui_font, size_px, tx, base, &display, TEXT, 0.0);
            }
        }
        c.restore_clip(old);

        // A page on its way: a bar that sweeps along the bottom edge of the toolbar, and what we wait for.
        if let Some(l) = &self.tabs[self.active].loading {
            let t = l.since.elapsed().as_secs_f32();
            let phase = (t * 0.9).fract();
            let (len, y1) = (vw * 0.3, top);
            let x0 = phase * (vw + len) - len;
            c.fill_rect(0.0, y1 - 2.5 * s, vw, y1, Color { r: 232, g: 233, b: 238, a: 255 });
            c.fill_rect(x0.max(0.0), y1 - 2.5 * s, (x0 + len).min(vw), y1, EMBER);
            if self.status.is_none() {
                let label = format!("Loading {}…", l.url.host_str().unwrap_or(""));
                let size_px = 12.0 * s;
                let tw = self.fonts.measure(self.ui_font, size_px, &label);
                let (bx1, by0) = (tw + 22.0 * s, h as f32 - 24.0 * s);
                tab_shape(c, -10.0 * s, by0, bx1, h as f32, 7.0 * s, INK);
                c.text(&mut self.fonts, self.ui_font, size_px, 10.0 * s, h as f32 - 8.0 * s, &label, Color::rgb(232, 233, 238), 0.0);
            }
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("browser")
            .with_inner_size(LogicalSize::new(self.size.0, self.size.1 + (TABS_H + TOOL_H) as u32))
            .with_min_inner_size(LogicalSize::new(420, 260));
        let window = Rc::new(el.create_window(attrs).expect("failed to create window"));
        let context = softbuffer::Context::new(window.clone()).expect("failed to create display context");
        self.surface = Some(softbuffer::Surface::new(&context, window.clone()).expect("failed to create surface"));
        let size = window.inner_size();
        self.scale = window.scale_factor() as f32;
        self.canvas = Canvas::new(size.width.max(1) as usize, size.height.max(1) as usize);
        self.window = Some(window);
        let url = self.initial.clone();
        self.load(url, true);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor as f32;
                self.redraw();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 100.0,
                    MouseScrollDelta::PixelDelta(p) => -p.y as f32,
                };
                self.scroll_by(dy);
            }
            WindowEvent::CursorLeft { .. } => {
                if self.hover != Hit::None || self.status.is_some() {
                    self.hover = Hit::None;
                    self.status = None;
                    self.redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                let hit = self.hit(self.cursor.0, self.cursor.1);
                let top = self.chrome();
                let tab = &self.tabs[self.active];
                let link = if hit == Hit::Page { tab.page.as_ref().and_then(|p| p.link_at(self.cursor.0, self.cursor.1 - top + tab.scroll)) } else { None };
                let status = link.as_ref().map(|u| u.to_string());
                if let Some(w) = &self.window {
                    w.set_cursor(match hit {
                        Hit::Address => CursorIcon::Text,
                        Hit::Page if link.is_some() => CursorIcon::Pointer,
                        _ => CursorIcon::Default,
                    });
                }
                if hit != self.hover || status != self.status {
                    self.hover = hit;
                    self.status = status;
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
                let hit = self.hit(self.cursor.0, self.cursor.1);
                match (button, hit) {
                    (MouseButton::Left, Hit::Tab(i)) => self.switch_tab(i),
                    (MouseButton::Left, Hit::TabClose(i)) | (MouseButton::Middle, Hit::Tab(i)) | (MouseButton::Middle, Hit::TabClose(i)) => self.close_tab(i, el),
                    (MouseButton::Left, Hit::NewTab) => self.new_tab(),
                    (MouseButton::Left, Hit::Back) | (MouseButton::Back, _) => self.go(-1),
                    (MouseButton::Left, Hit::Forward) | (MouseButton::Forward, _) => self.go(1),
                    (MouseButton::Left, Hit::Reload) => self.reload(),
                    (MouseButton::Left, Hit::Address) => {
                        if self.editing {
                            self.selected = false;
                            self.redraw();
                        } else {
                            self.focus_address();
                        }
                    }
                    (MouseButton::Left, Hit::Page) => {
                        if self.editing {
                            self.sync_address();
                        }
                        let top = self.chrome();
                        let at = (self.cursor.0, self.cursor.1 - top + self.tabs[self.active].scroll);
                        self.page_input("mousedown", Some(at), "");
                        self.page_input("mouseup", Some(at), "");
                        let go = self.page_input("click", Some(at), "");
                        let tab = &self.tabs[self.active];
                        let link = tab.page.as_ref().and_then(|p| p.link_at(at.0, at.1));
                        match link {
                            Some(u) if go => self.load(u, true),
                            _ => self.page_requests(),
                        }
                        self.redraw();
                    }
                    _ => {}
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let ctrl = self.mods.control_key() || self.mods.super_key();
                let alt = self.mods.alt_key();
                let vh = self.viewport().1;
                match &event.logical_key {
                    Key::Named(NamedKey::Enter) if self.editing => self.submit_address(),
                    Key::Named(NamedKey::Escape) if self.editing => self.sync_address(),
                    Key::Named(NamedKey::Backspace) if self.editing => {
                        if self.selected {
                            self.address.clear();
                        } else {
                            self.address.pop();
                        }
                        self.selected = false;
                    }
                    Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::ArrowRight) | Key::Named(NamedKey::End) | Key::Named(NamedKey::Home) if self.editing && !alt => self.selected = false,
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("l") => self.focus_address(),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("a") && self.editing => self.selected = !self.address.is_empty(),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("t") => self.new_tab(),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("w") => self.close_tab(self.active, el),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("r") => self.reload(),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("q") => el.exit(),
                    Key::Named(NamedKey::Tab) if ctrl => {
                        let n = self.tabs.len();
                        self.switch_tab(if self.mods.shift_key() { (self.active + n - 1) % n } else { (self.active + 1) % n });
                    }
                    Key::Named(NamedKey::F5) => self.reload(),
                    Key::Named(NamedKey::ArrowLeft) if alt => self.go(-1),
                    Key::Named(NamedKey::ArrowRight) if alt => self.go(1),
                    _ if self.editing => {
                        if let Some(t) = &event.text {
                            let typed: String = t.chars().filter(|c| !c.is_control()).collect();
                            if !ctrl && !typed.is_empty() {
                                if self.selected {
                                    self.address.clear();
                                    self.selected = false;
                                }
                                self.address.push_str(&typed);
                            }
                        }
                    }
                    // Keys go to the page first; it can cancel the window's own handling.
                    k if !ctrl && !alt && !self.page_input("keydown", None, &key_name(k)) => self.page_requests(),
                    Key::Named(NamedKey::ArrowDown) => self.scroll_by(40.0),
                    Key::Named(NamedKey::ArrowUp) => self.scroll_by(-40.0),
                    Key::Named(NamedKey::PageDown) | Key::Named(NamedKey::Space) => self.scroll_by(vh * 0.9),
                    Key::Named(NamedKey::PageUp) => self.scroll_by(-vh * 0.9),
                    Key::Named(NamedKey::Home) => self.scroll_by(-f32::MAX),
                    Key::Named(NamedKey::End) => self.scroll_by(f32::MAX),
                    _ => {}
                }
                self.redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if !self.editing => {
                self.page_input("keyup", None, &key_name(&event.logical_key));
                self.page_requests();
            }
            _ => {}
        }
    }

    /// Between window events: run page timers that have come due, and sleep until the next one.
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let (vw, vh) = self.viewport();
        let mut next: Option<std::time::Duration> = None;
        // Pages whose network work has finished are built; while any is on its way the bar animates.
        for i in 0..self.tabs.len() {
            let Some(l) = &self.tabs[i].loading else { continue };
            match l.rx.try_recv() {
                Ok(fetched) => {
                    let l = self.tabs[i].loading.take().unwrap();
                    self.net.warm = fetched;
                    self.finish_load(i, l.url, l.push);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let l = self.tabs[i].loading.take().unwrap();
                    self.finish_load(i, l.url, l.push);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    next = Some(std::time::Duration::from_millis(16));
                    if i == self.active {
                        self.redraw();
                    }
                }
            }
        }
        for i in 0..self.tabs.len() {
            let tab = &mut self.tabs[i];
            let scroll = tab.scroll;
            let Some(page) = tab.page.as_mut().filter(|p| p.is_live()) else { continue };
            let (dirty, wait) = page.pump(&mut self.net, &mut self.fonts, scroll, vw, vh);
            if dirty && i == self.active {
                page.layout(&mut self.net, &mut self.fonts, vw, vh);
                if let Some(w) = &self.window {
                    w.set_title(&if page.title.is_empty() { "browser".to_string() } else { format!("{} - browser", page.title) });
                    w.request_redraw();
                }
            }
            if let Some(w) = wait {
                // A background tab's timers are checked at most once a second.
                let w = if i == self.active { w } else { w.max(std::time::Duration::from_secs(1)) };
                next = Some(next.map_or(w, |n| n.min(w)));
            }
        }
        self.page_requests();
        el.set_control_flow(match next {
            Some(w) => ControlFlow::WaitUntil(std::time::Instant::now() + w.max(std::time::Duration::from_millis(1))),
            None => ControlFlow::Wait,
        });
    }
}

/// The DOM `key` value of a pressed key.
fn key_name(k: &Key) -> String {
    match k {
        Key::Character(c) => c.to_string(),
        Key::Named(NamedKey::Space) => " ".to_string(),
        Key::Named(n) => format!("{n:?}"),
        _ => "Unidentified".to_string(),
    }
}

fn new_app(url: Url, size: (u32, u32)) -> App {
    let mut fonts = Fonts::new();
    let ui_font = fonts.resolve(&["sans-serif".to_string()], 400, false);
    let ui_bold = fonts.resolve(&["sans-serif".to_string()], 700, false);
    App {
        window: None,
        surface: None,
        fonts,
        net: Net::default(),
        tabs: vec![Tab { loading: None, page: None, scroll: 0.0, history: Vec::new(), hist_pos: 0 }],
        active: 0,
        canvas: Canvas::new(1, 1),
        initial: url,
        size,
        address: String::new(),
        editing: false,
        selected: false,
        mods: ModifiersState::empty(),
        cursor: (0.0, 0.0),
        hover: Hit::None,
        status: None,
        scale: 1.0,
        ui_font,
        ui_bold,
    }
}

pub fn run(url: Url, size: (u32, u32)) {
    let event_loop = EventLoop::new().expect("failed to create event loop");
    let mut app = new_app(url, size);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("error: {e}");
    }
}

/// Render the window, chrome included, without opening it: one tab per URL, the first one active.
pub fn snapshot(urls: &[Url], size: (u32, u32), scale: f32) -> Canvas {
    let mut app = new_app(urls[0].clone(), size);
    app.scale = scale;
    let (w, h) = (size.0, size.1 + ((TABS_H + TOOL_H) * scale) as u32);
    app.canvas = Canvas::new(w as usize, h as usize);
    for (i, u) in urls.iter().enumerate() {
        if i > 0 {
            app.tabs.push(Tab { loading: None, page: None, scroll: 0.0, history: Vec::new(), hist_pos: 0 });
        }
        app.active = i;
        app.load(u.clone(), true);
    }
    app.active = 0;
    app.sync_address();
    app.render(w, h);
    app.hover = Hit::None;
    std::mem::replace(&mut app.canvas, Canvas::new(1, 1))
}
