//! The browser window: toolbar, address bar, scrolling, navigation.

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
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowId};

const BAR: f32 = 40.0;

const START_PAGE: &str = "<!DOCTYPE html><title>New Tab</title>\
<body style='font-family:sans-serif;margin:0;background:#f6f7f9'>\
<div style='margin:120px auto;width:560px;text-align:center'>\
<h1 style='font-size:44px;margin:0;color:#1f2937'>browser</h1>\
<p style='color:#6b7280'>A from-scratch web browser engine written in Rust.</p>\
<p style='color:#6b7280;font-size:14px'>Press Ctrl+L and type an address. Alt+Left / Alt+Right to go back and forward. F5 reloads.</p>\
</div>";

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fonts: Fonts,
    net: Net,
    page: Option<Page>,
    canvas: Canvas,
    scroll: f32,
    history: Vec<Url>,
    hist_pos: usize,
    initial: Url,
    size: (u32, u32),
    address: String,
    editing: bool,
    mods: ModifiersState,
    cursor: (f32, f32),
    ui_font: usize,
}

impl App {
    fn viewport(&self) -> (f32, f32) {
        (self.canvas.w as f32, (self.canvas.h as f32 - BAR).max(1.0))
    }

    fn load(&mut self, url: Url, push: bool) {
        let (vw, vh) = self.viewport();
        let page = if url.as_str() == "about:blank" {
            Page::from_html(&url, START_PAGE, &mut self.net, &mut self.fonts, vw, vh)
        } else {
            Page::load(&url, &mut self.net, &mut self.fonts, vw, vh)
        };
        if push {
            self.history.truncate(self.hist_pos + 1);
            if self.history.last() != Some(&page.url) {
                self.history.push(page.url.clone());
            }
            self.hist_pos = self.history.len() - 1;
        }
        self.address = if page.url.as_str() == "about:blank" { String::new() } else { page.url.to_string() };
        self.editing = false;
        self.scroll = 0.0;
        if let Some(w) = &self.window {
            w.set_title(&if page.title.is_empty() { "browser".to_string() } else { format!("{} - browser", page.title) });
            w.request_redraw();
        }
        self.page = Some(page);
    }

    fn go(&mut self, delta: isize) {
        let target = self.hist_pos as isize + delta;
        if target >= 0 && (target as usize) < self.history.len() {
            self.hist_pos = target as usize;
            let url = self.history[self.hist_pos].clone();
            self.load(url, false);
        }
    }

    fn max_scroll(&self) -> f32 {
        let vh = self.viewport().1;
        self.page.as_ref().map(|p| (p.height - vh).max(0.0)).unwrap_or(0.0)
    }

    fn scroll_by(&mut self, dy: f32) {
        let s = (self.scroll + dy).clamp(0.0, self.max_scroll());
        if s != self.scroll {
            self.scroll = s;
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }

    fn draw(&mut self) {
        let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else { return };
        let size = window.inner_size();
        let (w, h) = (size.width.max(1), size.height.max(1));
        if self.canvas.w != w as usize || self.canvas.h != h as usize {
            self.canvas = Canvas::new(w as usize, h as usize);
        }
        let (vw, vh) = (w as f32, (h as f32 - BAR).max(1.0));
        if let Some(page) = &mut self.page {
            page.layout(&mut self.net, &mut self.fonts, vw, vh);
            self.scroll = self.scroll.clamp(0.0, (page.height - vh).max(0.0));
            page.paint(&mut self.canvas, &mut self.fonts, BAR, self.scroll);
            // Scrollbar thumb.
            if page.height > vh + 1.0 {
                let th = (vh * vh / page.height).max(24.0);
                let ty = BAR + (vh - th) * self.scroll / (page.height - vh);
                self.canvas.fill_rect(vw - 9.0, ty, vw - 3.0, ty + th, Color { r: 0, g: 0, b: 0, a: 90 });
            }
        }
        // Toolbar.
        let c = &mut self.canvas;
        c.fill_rect(0.0, 0.0, vw, BAR, Color::rgb(241, 243, 244));
        c.fill_rect(0.0, BAR - 1.0, vw, BAR, Color::rgb(208, 212, 217));
        let (fx0, fx1) = (12.0, vw - 12.0);
        let border = if self.editing { Color::rgb(26, 115, 232) } else { Color::rgb(208, 212, 217) };
        c.fill_rect(fx0 - 1.0, 6.0, fx1 + 1.0, BAR - 7.0, border);
        c.fill_rect(fx0, 7.0, fx1, BAR - 8.0, Color::WHITE);
        let shown = if self.address.is_empty() && !self.editing { "Search or enter address" } else { self.address.as_str() };
        let color = if self.address.is_empty() && !self.editing { Color::rgb(128, 134, 139) } else { Color::rgb(32, 33, 36) };
        let old = c.set_clip(fx0 + 4.0, 0.0, fx1 - 4.0, BAR);
        c.text(&mut self.fonts, self.ui_font, 14.0, fx0 + 8.0, 25.0, shown, color, 0.0);
        if self.editing {
            let tw = self.fonts.measure(self.ui_font, 14.0, &self.address);
            c.fill_rect(fx0 + 8.0 + tw + 1.0, 11.0, fx0 + 8.0 + tw + 2.0, BAR - 12.0, Color::rgb(32, 33, 36));
        }
        c.restore_clip(old);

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
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("browser").with_inner_size(LogicalSize::new(self.size.0, self.size.1 + BAR as u32));
        let window = Rc::new(el.create_window(attrs).expect("failed to create window"));
        let context = softbuffer::Context::new(window.clone()).expect("failed to create display context");
        self.surface = Some(softbuffer::Surface::new(&context, window.clone()).expect("failed to create surface"));
        let size = window.inner_size();
        self.canvas = Canvas::new(size.width.max(1) as usize, size.height.max(1) as usize);
        self.window = Some(window);
        let url = self.initial.clone();
        self.load(url, true);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) => {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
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
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                let over_link = self.cursor.1 >= BAR
                    && self.page.as_ref().is_some_and(|p| p.link_at(self.cursor.0, self.cursor.1 - BAR + self.scroll).is_some());
                if let Some(w) = &self.window {
                    w.set_cursor(if over_link { CursorIcon::Pointer } else if self.cursor.1 < BAR { CursorIcon::Text } else { CursorIcon::Default });
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => match button {
                MouseButton::Left => {
                    if self.cursor.1 < BAR {
                        self.editing = true;
                        self.address.clear();
                    } else {
                        self.editing = false;
                        let link = self.page.as_ref().and_then(|p| p.link_at(self.cursor.0, self.cursor.1 - BAR + self.scroll));
                        if let Some(u) = link {
                            self.load(u, true);
                        }
                    }
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
                MouseButton::Back => self.go(-1),
                MouseButton::Forward => self.go(1),
                _ => {}
            },
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let ctrl = self.mods.control_key() || self.mods.super_key();
                let alt = self.mods.alt_key();
                let vh = self.viewport().1;
                match &event.logical_key {
                    Key::Named(NamedKey::Enter) if self.editing => {
                        let text = self.address.trim().to_string();
                        if !text.is_empty() {
                            let url = if text.contains(' ') || (!text.contains('.') && !text.contains(':') && !text.contains('/')) {
                                let q: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
                                Url::parse(&format!("https://html.duckduckgo.com/html/?q={q}")).unwrap()
                            } else {
                                crate::to_url(&text)
                            };
                            self.load(url, true);
                        }
                    }
                    Key::Named(NamedKey::Escape) if self.editing => {
                        self.editing = false;
                        self.address = self.page.as_ref().map(|p| p.url.to_string()).unwrap_or_default();
                    }
                    Key::Named(NamedKey::Backspace) if self.editing => {
                        self.address.pop();
                    }
                    Key::Character(s) if ctrl && s.eq_ignore_ascii_case("l") => {
                        self.editing = true;
                        self.address.clear();
                    }
                    Key::Character(s) if ctrl && s.eq_ignore_ascii_case("r") => {
                        if let Some(u) = self.page.as_ref().map(|p| p.url.clone()) {
                            self.load(u, false);
                        }
                    }
                    Key::Character(s) if ctrl && s.eq_ignore_ascii_case("q") => el.exit(),
                    Key::Named(NamedKey::F5) => {
                        if let Some(u) = self.page.as_ref().map(|p| p.url.clone()) {
                            self.load(u, false);
                        }
                    }
                    Key::Named(NamedKey::ArrowLeft) if alt => self.go(-1),
                    Key::Named(NamedKey::ArrowRight) if alt => self.go(1),
                    _ if self.editing => {
                        if let Some(t) = &event.text {
                            if !ctrl {
                                self.address.extend(t.chars().filter(|c| !c.is_control()));
                            }
                        }
                    }
                    Key::Named(NamedKey::ArrowDown) => self.scroll_by(40.0),
                    Key::Named(NamedKey::ArrowUp) => self.scroll_by(-40.0),
                    Key::Named(NamedKey::PageDown) | Key::Named(NamedKey::Space) => self.scroll_by(vh * 0.9),
                    Key::Named(NamedKey::PageUp) => self.scroll_by(-vh * 0.9),
                    Key::Named(NamedKey::Home) => self.scroll_by(-f32::MAX),
                    Key::Named(NamedKey::End) => self.scroll_by(f32::MAX),
                    _ => {}
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }
}

pub fn run(url: Url, size: (u32, u32)) {
    let event_loop = EventLoop::new().expect("failed to create event loop");
    let mut fonts = Fonts::new();
    let ui_font = fonts.resolve(&["sans-serif".to_string()], 400, false);
    let mut app = App {
        window: None,
        surface: None,
        fonts,
        net: Net::default(),
        page: None,
        canvas: Canvas::new(1, 1),
        scroll: 0.0,
        history: Vec::new(),
        hist_pos: 0,
        initial: url,
        size,
        address: String::new(),
        editing: false,
        mods: ModifiersState::empty(),
        cursor: (0.0, 0.0),
        ui_font,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("error: {e}");
    }
}
