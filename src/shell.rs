//! The browser window: tab strip, toolbar, address bar, scrolling, navigation.
//!
//! The look: an ink-dark menu bar and tab strip over a warm paper toolbar, with a single ember
//! accent that marks the active tab and keyboard focus. There is no toolkit underneath: the
//! menus are drawn and answered here like the rest (what they hold is in `menu`).

use crate::css::Color;
use crate::font::Fonts;
use crate::interact::{Edit, Editable};
use crate::menu::{self, Act, Panel};
use crate::paint::Canvas;
use crate::tabhost::{Cmd, Frame, Note, Remote};
use std::num::NonZeroU32;
use std::rc::Rc;
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

/// The window has no title bar from the system: its top row is the menu bar, with the buttons that
/// put the window away, fill the screen with it and close it at the end, and it is moved by its
/// empty places. A Mac keeps the bar it gives, with the buttons where its users look for them.
const OWN_FRAME: bool = cfg!(not(target_os = "macos"));
/// How wide each of the three window buttons is.
const WIN_W: f32 = 44.0;
/// How near an edge of the window the pointer takes hold of it to change its size.
const EDGE: f32 = 5.0;
/// The edges and corners a window is sized by, as `Hit::Edge` counts them.
const EDGES: [(ResizeDirection, CursorIcon); 8] = [
    (ResizeDirection::North, CursorIcon::NsResize),
    (ResizeDirection::South, CursorIcon::NsResize),
    (ResizeDirection::West, CursorIcon::EwResize),
    (ResizeDirection::East, CursorIcon::EwResize),
    (ResizeDirection::NorthWest, CursorIcon::NwseResize),
    (ResizeDirection::SouthEast, CursorIcon::NwseResize),
    (ResizeDirection::NorthEast, CursorIcon::NeswResize),
    (ResizeDirection::SouthWest, CursorIcon::NeswResize),
];

/// Which edge or corner of a window of this size a point takes hold of, if any.
fn edge_at(x: f32, y: f32, w: f32, h: f32, reach: f32) -> Option<u8> {
    let (top, bottom, left, right) = (y < reach, y >= h - reach, x < reach, x >= w - reach);
    // Corners reach a little further along each side.
    let near = reach * 3.0;
    let (ntop, nbottom, nleft, nright) = (y < near, y >= h - near, x < near, x >= w - near);
    Some(match () {
        _ if (top && nleft) || (left && ntop) => 4,
        _ if (bottom && nright) || (right && nbottom) => 5,
        _ if (top && nright) || (right && ntop) => 6,
        _ if (bottom && nleft) || (left && nbottom) => 7,
        _ if top => 0,
        _ if bottom => 1,
        _ if left => 2,
        _ if right => 3,
        _ => return None,
    })
}

mod dev;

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
    /// The mark at the end of the address field: is this page one to come back to?
    Mark,
    /// How much the page is enlarged, shown in the address field while it is.
    Zoom,
    /// A title of the menu bar.
    Menu(usize),
    /// A button of the window itself: put it away (0), fill the screen or not (1), close (2).
    Win(u8),
    /// An empty place of the top rows, by which the window is moved.
    Drag,
    /// An edge or corner of the window, by which it is sized: see `EDGES`.
    Edge(u8),
    Page,
}

/// A menu that is open.
struct Open {
    /// Which of the bar's it is; `None` for one opened at a place with the other button.
    bar: Option<usize>,
    rows: Vec<menu::Row>,
    /// The row in hand.
    at: Option<usize>,
    /// Where its corner was asked to be.
    corner: (f32, f32),
    /// It was opened on the page: its editing entries are for the page, whatever else has the focus.
    page: bool,
}

/// What came of asking the user for a file: `None` if there was no way to ask.
type Chosen = Option<Option<std::path::PathBuf>>;

/// A page on its way: the tab's page thread is fetching and building it.
struct Loading {
    url: Url,
    since: std::time::Instant,
    /// What the page thread says it is doing.
    stage: &'static str,
}

/// Called from page threads to wake the window when they have something for it.
type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

struct Tab {
    /// The thread the tab's page lives on.
    remote: Remote,
    loading: Option<Loading>,
    /// Counts the loads asked for, so that the answer to an older one is not taken for the latest.
    load_id: u64,
    /// The page as the page thread last painted it.
    frame: Option<Frame>,
    title: String,
    url: Option<Url>,
    /// The height of the whole document.
    height: f32,
    /// The link under the pointer.
    link: Option<Url>,
    scroll: f32,
    /// The view the page thread was last told of: scroll offset and viewport size.
    sent: (f32, f32, f32, f32),
    /// How much the user has enlarged the page.
    zoom: f32,
    history: Vec<Url>,
    hist_pos: usize,
    /// What is being looked for in the page, while the bar for it is open.
    find: Option<String>,
    /// The page is among the bookmarks.
    marked: bool,
    /// Only the article of the page is shown.
    reader: bool,
    /// Which of the places it shows at is in hand (from one), and how many there are.
    found: (usize, usize),
    /// What the page has for the Edit menu to act on, as of its last frame.
    editable: Editable,
    /// The developer tools, while they show.
    dev: Option<Box<dev::Panel>>,
}

impl Tab {
    fn new(wake: &Wake) -> Tab {
        let wake = wake.clone();
        Tab { remote: crate::tabhost::spawn(move || wake()), loading: None, load_id: 0, frame: None, title: String::new(), url: None, height: 0.0, link: None, scroll: 0.0, sent: (0.0, 0.0, 0.0, 0.0),
            zoom: 1.0, history: Vec::new(), hist_pos: 0, find: None, found: (0, 0), marked: false, reader: false, editable: Editable::default(), dev: None }
    }
}

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fonts: Fonts,
    wake: Wake,
    /// Without a window (a snapshot) pages run their scripts to the end instead of staying live.
    live: bool,
    tabs: Vec<Tab>,
    active: usize,
    canvas: Canvas,
    initial: Url,
    size: (u32, u32),
    address: String,
    editing: bool,
    /// What a place the user has been to would finish the typed address with.
    hint: Option<String>,
    /// The whole address is selected: the next key replaces it.
    selected: bool,
    mods: ModifiersState,
    cursor: (f32, f32),
    /// When and where on the page the button last went down, and how many times in a row.
    last_press: Option<(std::time::Instant, (f32, f32), u32)>,
    /// When and where an empty place of the top rows was last pressed.
    last_drag: Option<(std::time::Instant, (f32, f32))>,
    /// The button went down on the page and is still down.
    pressing: bool,
    hover: Hit,
    status: Option<String>,
    /// Something told for a few seconds in the status line's place, and when it was said.
    notice: Option<(String, std::time::Instant)>,
    scale: f32,
    ui_font: usize,
    ui_bold: usize,
    /// The menu that is open.
    menu: Option<Open>,
    /// Alt went down and nothing else has since: letting go of it opens the menus.
    alt_alone: bool,
    /// Where in the window the other button went down on the page; its menu opens there once the page has said what is at the place.
    spot_at: Option<(f32, f32)>,
    /// The link at that place.
    spot_link: Option<Url>,
    /// What was last copied here, for when the system has no clipboard.
    clip: String,
    /// The user is being asked for a file to open; the answer comes here.
    choosing: bool,
    files: (std::sync::mpsc::Sender<Chosen>, std::sync::mpsc::Receiver<Chosen>),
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
        ((menu::BAR_H + TABS_H + TOOL_H) * self.scale).round()
    }

    fn viewport(&self) -> (f32, f32) {
        let v = page_view((self.canvas.w as f32, (self.canvas.h as f32 - self.chrome() - self.dev_h()).max(1.0)), self.scale, self.tabs[self.active].zoom);
        (v.0, v.1)
    }

    /// Window pixels per CSS pixel in a tab: the display's scale times the tab's zoom.
    fn page_scale(&self, i: usize) -> f32 {
        self.scale * self.tabs[i].zoom
    }

    /// The point of the document under the pointer.
    fn on_page(&self) -> (f32, f32) {
        let s = self.page_scale(self.active);
        (self.cursor.0 / s, (self.cursor.1 - self.chrome()) / s + self.tabs[self.active].scroll)
    }

    /// Zoom the page in (`by` > 0), out, or back to its own size (0).
    fn zoom(&mut self, by: i32) {
        let tab = self.tab();
        tab.zoom = menu::zoomed(tab.zoom, by);
        self.send_view(self.active);
        self.redraw();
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
        ([26.0 * s, 62.0 * s, 98.0 * s], (menu::BAR_H + TABS_H + TOOL_H / 2.0) * s, 15.0 * s)
    }

    /// The address field: x0, y0, x1, y1.
    fn field(&self) -> (f32, f32, f32, f32) {
        let s = self.scale;
        let top = menu::BAR_H + TABS_H;
        (124.0 * s, (top + 7.0) * s, self.canvas.w as f32 - 14.0 * s, (top + TOOL_H - 7.0) * s)
    }

    /// Where each title of the menu bar begins and ends.
    fn titles(&mut self) -> Vec<(f32, f32)> {
        let (s, font, fonts) = (self.scale, self.ui_font, &mut self.fonts);
        menu::titles(s, |t| fonts.measure(font, 12.5 * s, t))
    }

    /// Where the open menu is.
    fn panel(&mut self) -> Option<Panel> {
        let st = self.state();
        let m = self.menu.as_ref()?;
        let (s, font, fonts) = (self.scale, self.ui_font, &mut self.fonts);
        Some(Panel::new(&m.rows, &st, m.corner, (self.canvas.w as f32, self.canvas.h as f32), s, |t| fonts.measure(font, 13.0 * s, t)))
    }

    /// What the menu entries depend on: the tab on show and whatever has the focus.
    fn state(&self) -> menu::State {
        let tab = &self.tabs[self.active];
        let on_page = self.menu.as_ref().is_some_and(|m| m.page);
        let (cut, copy, paste) = if !on_page && self.editing {
            (!self.address.is_empty(), !self.address.is_empty(), true)
        } else if let (false, Some(text)) = (on_page, &tab.find) {
            (!text.is_empty(), !text.is_empty(), true)
        } else {
            (tab.editable.field && tab.editable.picked, tab.editable.picked, tab.editable.field)
        };
        menu::State {
            back: tab.hist_pos > 0,
            forward: tab.hist_pos + 1 < tab.history.len(),
            page: tab.url.as_ref().is_some_and(|u| u.as_str() != "about:blank"),
            cut,
            copy,
            paste,
            marked: tab.marked,
            reader: tab.reader,
            zoom: tab.zoom,
            link: self.spot_link.is_some(),
        }
    }

    fn open_menu(&mut self, i: usize, first: bool) {
        let x = self.titles()[i].0;
        self.spot_link = None;
        self.menu = Some(Open { bar: Some(i), rows: menu::BAR[i].rows.to_vec(), at: None, corner: (x, (menu::BAR_H * self.scale).round()), page: false });
        self.menu_opened(first);
    }

    /// Open a menu at a place in the window.
    fn open_at(&mut self, rows: Vec<menu::Row>, at: (f32, f32), page: bool) {
        self.menu = Some(Open { bar: None, rows, at: None, corner: at, page });
        self.menu_opened(false);
    }

    fn menu_opened(&mut self, first: bool) {
        let st = self.state();
        if let (true, Some(m)) = (first, &mut self.menu) {
            m.at = menu::step(&m.rows, &st, None, false);
        }
        // The page is not pointed at while a menu is open.
        self.tabs[self.active].remote.send(Cmd::Leave);
        self.tabs[self.active].link = None;
        self.status = None;
        if let Some(w) = &self.window {
            w.set_cursor(CursorIcon::Default);
        }
        self.redraw();
    }

    fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            self.redraw();
        }
    }

    /// The pointer moved while a menu is open.
    fn menu_hover(&mut self) {
        let (x, y) = self.cursor;
        let hit = self.hit(x, y);
        if let (Hit::Menu(i), Some(Some(j))) = (hit, self.menu.as_ref().map(|m| m.bar)) {
            if i != j {
                self.open_menu(i, false);
            }
        }
        let Some(panel) = self.panel() else { return };
        let st = self.state();
        let hover = if matches!(hit, Hit::Menu(_)) { hit } else { Hit::None };
        let Some(m) = &mut self.menu else { return };
        // Off the menu, the row the keys got to stays in hand.
        let at = if panel.holds(x, y) { panel.row_at(x, y).filter(|&i| m.rows[i].is_some_and(|a| a.enabled(&st))) } else { m.at };
        if at != m.at || hover != self.hover {
            m.at = at;
            self.hover = hover;
            self.redraw();
        }
    }

    /// A button went down while a menu is open: on an entry it is chosen; anywhere else the
    /// menu closes. Answers what is then to be done (see `run`).
    fn menu_press(&mut self, button: MouseButton) -> Option<Act> {
        let (x, y) = self.cursor;
        if let Some(p) = self.panel().filter(|p| p.holds(x, y)) {
            let st = self.state();
            let act = p.row_at(x, y).and_then(|i| self.menu.as_ref()?.rows[i]).filter(|a| a.enabled(&st));
            return match (button, act) {
                (MouseButton::Left, Some(act)) => self.choose(act),
                _ => None,
            };
        }
        let hit = self.hit(x, y);
        let was = self.menu.as_ref().and_then(|m| m.bar);
        self.close_menu();
        if let (MouseButton::Left, Hit::Menu(i)) = (button, hit) {
            if was != Some(i) {
                self.open_menu(i, false);
            }
        }
        None
    }

    /// An entry of the open menu was chosen: the menu closes. Answers what is to be done (see
    /// `run`), unless it was an editing entry of a menu opened on the page, which goes straight there.
    fn choose(&mut self, act: Act) -> Option<Act> {
        let on_page = self.menu.take().is_some_and(|m| m.page);
        self.redraw();
        match act.edit() {
            Some(what) if on_page => {
                self.tabs[self.active].remote.send(Cmd::Edit(what));
                None
            }
            _ => Some(act),
        }
    }

    /// Alt was let go. With nothing else pressed meanwhile, the menus open, or close.
    fn alt_released(&mut self) {
        if std::mem::take(&mut self.alt_alone) {
            if self.menu.is_some() { self.close_menu() } else { self.open_menu(0, false) }
        }
    }

    /// The keys that open the menus, and every key while one is open. Answers whether the key
    /// was used up, and what an entry chosen with it stands for (see `run`).
    fn menu_key(&mut self, key: &Key, repeat: bool) -> (bool, Option<Act>) {
        let ctrl = self.mods.control_key() || self.mods.super_key();
        if matches!(key, Key::Named(NamedKey::Alt)) {
            if !repeat {
                self.alt_alone = !ctrl && !self.mods.shift_key();
            }
            return (self.menu.is_some(), None);
        }
        self.alt_alone = false;
        let lettered = match key {
            Key::Character(c) if self.mods.alt_key() && !ctrl => menu::lettered(c),
            _ => None,
        };
        if self.menu.is_none() {
            match (key, lettered) {
                (Key::Named(NamedKey::F10), _) => self.open_menu(0, true),
                (_, Some(i)) => self.open_menu(i, true),
                _ => return (false, None),
            }
            return (true, None);
        }
        let st = self.state();
        let Some(m) = &mut self.menu else { return (false, None) };
        let n = menu::BAR.len();
        let mut chosen = None;
        match key {
            Key::Named(NamedKey::Escape | NamedKey::F10) => self.close_menu(),
            Key::Named(NamedKey::ArrowDown) => m.at = menu::step(&m.rows, &st, m.at, false),
            Key::Named(NamedKey::ArrowUp) => m.at = menu::step(&m.rows, &st, m.at, true),
            Key::Named(NamedKey::Home) => m.at = menu::step(&m.rows, &st, None, false),
            Key::Named(NamedKey::End) => m.at = menu::step(&m.rows, &st, None, true),
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) => {
                if let Some(i) = m.bar {
                    self.open_menu(if matches!(key, Key::Named(NamedKey::ArrowLeft)) { (i + n - 1) % n } else { (i + 1) % n }, true);
                }
            }
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                if let Some(act) = m.at.and_then(|a| m.rows[a]).filter(|a| a.enabled(&st)) {
                    chosen = self.choose(act);
                }
            }
            Key::Character(_) if lettered.is_some() => self.open_menu(lettered.unwrap_or(0), true),
            // A letter goes to the entry that begins with it, and chooses it if it is the only one.
            Key::Character(c) => {
                let found = menu::beginning(&m.rows, &st, c);
                match found[..] {
                    [] => {}
                    [only] => {
                        if let Some(act) = m.rows[only] {
                            chosen = self.choose(act);
                        }
                    }
                    _ => m.at = found.iter().copied().find(|&i| m.at.is_none_or(|a| i > a)).or(found.first().copied()),
                }
            }
            _ => {}
        }
        (true, chosen)
    }

    /// Do what a menu entry, or the key named beside it, stands for.
    fn run(&mut self, act: Act, el: &ActiveEventLoop) {
        match act {
            Act::NewTab => self.new_tab(),
            Act::NewWindow => new_window(crate::ext::private()),
            Act::NewPrivate => new_window(true),
            Act::OpenFile => self.open_file(),
            Act::CloseTab => self.close_tab(self.active, el),
            Act::Quit => el.exit(),
            Act::Cut => self.edit(Edit::Cut),
            Act::Copy => self.edit(Edit::Copy),
            Act::Paste => self.edit(Edit::Paste),
            Act::SelectAll => self.edit(Edit::SelectAll),
            Act::Find => self.find(),
            Act::ZoomIn => self.zoom(1),
            Act::ZoomOut => self.zoom(-1),
            Act::ZoomReset => self.zoom(0),
            Act::Reload => self.reload(),
            Act::Reader => self.read(),
            Act::DevTools => self.toggle_devtools(),
            Act::Back => self.go(-1),
            Act::Forward => self.go(1),
            Act::History => self.open("about:history"),
            Act::ClearHistory => self.forget(),
            Act::Mark => self.mark(),
            Act::Bookmarks => self.open("about:bookmarks"),
            Act::Help => self.open("about:help"),
            Act::About => self.open("about:swish"),
            Act::OpenLink => {
                if let Some(url) = self.spot_link.take() {
                    self.tabs.push(Tab::new(&self.wake));
                    self.load_tab(self.tabs.len() - 1, url, true);
                }
            }
            Act::CopyLink => {
                if let Some(url) = self.spot_link.take() {
                    crate::interact::copy(&mut self.clip, url.as_str());
                }
            }
        }
    }

    /// Cut, copy, paste or select all in whatever has the focus: the address, what is looked
    /// for, or else the page (its focused field, or the text picked out of it).
    fn edit(&mut self, what: Edit) {
        if self.editing {
            menu::edit_line(&mut self.address, &mut self.selected, what, &mut self.clip);
            self.hint = None;
        } else if let Some(text) = &mut self.tabs[self.active].find {
            let before = text.clone();
            menu::edit_line(text, &mut false, what, &mut self.clip);
            if *text != before {
                self.seek(0);
            }
        } else {
            self.tabs[self.active].remote.send(Cmd::Edit(what));
        }
        self.redraw();
    }

    /// Open the bar for finding text in the page.
    fn find(&mut self) {
        if self.editing {
            self.sync_address();
        }
        self.tab().find.get_or_insert_with(String::new);
        self.redraw();
    }

    /// Forget where the user has been.
    fn forget(&mut self) {
        crate::places::forget();
        if self.tab().url.as_ref().is_some_and(|u| u.as_str() == "about:history") {
            self.reload();
        }
    }

    /// Ask the user for a file and show it. The asking is done off this thread, by the
    /// system's own file chooser; the answer is taken in `files_chosen`.
    fn open_file(&mut self) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let (tx, wake) = (self.files.0.clone(), self.wake.clone());
        let spawned = std::thread::Builder::new().name("file chooser".into()).spawn(move || {
            let _ = tx.send(choose_file());
            wake();
        });
        if spawned.is_err() {
            let _ = self.files.0.send(None);
        }
    }

    fn files_chosen(&mut self) {
        while let Ok(chosen) = self.files.1.try_recv() {
            self.choosing = false;
            match chosen {
                Some(Some(path)) => {
                    if let Ok(url) = Url::from_file_path(&path) {
                        self.load(url, true);
                    }
                }
                Some(None) => {}
                None => {
                    self.focus_address();
                    self.status = Some("There is no file chooser here: type the path of the file as the address".to_string());
                }
            }
            self.redraw();
        }
    }

    fn hit(&mut self, x: f32, y: f32) -> Hit {
        let s = self.scale;
        // A window that does not fill the screen is sized by its edges.
        if let Some(w) = self.window.as_ref().filter(|w| OWN_FRAME && !w.is_maximized()) {
            let size = w.inner_size();
            if let Some(k) = edge_at(x, y, size.width as f32, size.height as f32, EDGE * s) {
                return Hit::Edge(k);
            }
        }
        if y >= self.chrome() {
            return Hit::Page;
        }
        let empty = if OWN_FRAME { Hit::Drag } else { Hit::None };
        if y < menu::BAR_H * s {
            if OWN_FRAME && x >= self.canvas.w as f32 - 3.0 * WIN_W * s {
                return Hit::Win((2.0 - ((self.canvas.w as f32 - x) / (WIN_W * s)).floor()).clamp(0.0, 2.0) as u8);
            }
            return menu::title_at(&self.titles(), x).map_or(empty, Hit::Menu);
        }
        let y = y - menu::BAR_H * s;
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
            return empty;
        }
        let y = y + menu::BAR_H * s;
        let (xs, cy, r) = self.buttons();
        for (i, h) in [Hit::Back, Hit::Forward, Hit::Reload].into_iter().enumerate() {
            if (x - xs[i]).abs() <= r && (y - cy).abs() <= r {
                return h;
            }
        }
        let f = self.field();
        if x >= f.0 && x <= f.2 && y >= f.1 && y <= f.3 {
            let tab = &self.tabs[self.active];
            if x > f.2 - 34.0 * s && !self.editing && tab.url.is_some() {
                Hit::Mark
            } else if x > f.2 - 86.0 * s && x <= f.2 - 36.0 * s && !self.editing && (tab.zoom - 1.0).abs() > 0.001 {
                Hit::Zoom
            } else {
                Hit::Address
            }
        } else {
            Hit::None
        }
    }

    fn sync_address(&mut self) {
        let tab = &self.tabs[self.active];
        let url = tab.loading.as_ref().map(|l| l.url.clone()).or_else(|| tab.url.clone());
        self.address = match url {
            Some(u) if u.as_str() != "about:blank" => u.to_string(),
            _ => String::new(),
        };
        self.editing = false;
        self.selected = false;
        self.hint = None;
        let title = self.tabs[self.active].title.clone();
        if let Some(w) = &self.window {
            w.set_title(&window_title(&title));
        }
    }

    /// Tell a tab's page thread where the window is looking, if that changed.
    fn send_view(&mut self, i: usize) {
        let (vw, vh, scale) = page_view((self.canvas.w as f32, (self.canvas.h as f32 - self.chrome() - if i == self.active { self.dev_h() } else { 0.0 }).max(1.0)), self.scale, self.tabs[i].zoom);
        let tab = &mut self.tabs[i];
        let view = (tab.scroll, vw, vh, scale);
        if tab.sent != view {
            tab.sent = view;
            tab.remote.send(Cmd::View { scroll: view.0, vw: view.1, vh: view.2, scale });
        }
    }

    /// Go to a URL in the active tab.
    fn load(&mut self, url: Url, push: bool) {
        self.load_tab(self.active, url, push);
    }

    /// Go to a URL in a tab. The tab's page thread does the work; the window shows progress and
    /// goes on answering until the thread says the page is built.
    fn load_tab(&mut self, i: usize, url: Url, push: bool) {
        self.send_view(i);
        let start_page = (url.as_str() == "about:blank").then(|| crate::brand::START_PAGE.as_str());
        let live = self.live;
        let tab = &mut self.tabs[i];
        tab.load_id += 1;
        tab.remote.send(Cmd::Load { id: tab.load_id, url: url.clone(), push, start_page, live });
        tab.loading = Some(Loading { url: url.clone(), since: std::time::Instant::now(), stage: "Loading" });
        tab.link = None;
        if i == self.active {
            self.address = if start_page.is_some() { String::new() } else { url.to_string() };
            self.editing = false;
            self.selected = false;
            self.status = None;
            self.redraw();
        }
    }

    /// Take in something a tab's page thread sent.
    fn note(&mut self, i: usize, note: Note) {
        let active = i == self.active;
        let vh = self.viewport().1;
        match note {
            Note::Stage(stage) => {
                if let Some(l) = &mut self.tabs[i].loading {
                    l.stage = stage;
                }
            }
            Note::Loaded { id, url, push } => {
                let tab = &mut self.tabs[i];
                if id != tab.load_id {
                    // Another address was asked for since.
                    return;
                }
                tab.loading = None;
                // What was being looked for is looked for in the new page.
                tab.found = (0, 0);
                if let Some(text) = tab.find.clone().filter(|t| !t.is_empty()) {
                    tab.remote.send(Cmd::Find { text, step: 0 });
                }
                if push {
                    tab.history.truncate(tab.hist_pos + 1);
                    if tab.history.last() != Some(&url) {
                        tab.history.push(url.clone());
                    }
                    tab.hist_pos = tab.history.len() - 1;
                }
                tab.scroll = 0.0;
                tab.sent.0 = 0.0;
                tab.reader = false;
                if self.live {
                    if push {
                        crate::places::visit(&url);
                    }
                    tab.marked = crate::places::marked(&url);
                }
                tab.url = Some(url);
                tab.title.clear();
                if active {
                    self.status = None;
                    // Someone typing the next address keeps what they typed.
                    if !self.editing {
                        self.sync_address();
                    }
                }
            }
            Note::Notice(text) => {
                self.notice = Some((text, std::time::Instant::now()));
                self.redraw();
            }
            Note::Stayed { id } => {
                let tab = &mut self.tabs[i];
                if id == tab.load_id {
                    tab.loading = None;
                    if active && !self.editing {
                        self.sync_address();
                    }
                    self.redraw();
                }
            }
            Note::Frame(frame) => {
                let tab = &mut self.tabs[i];
                tab.height = frame.height;
                tab.editable = frame.editable;
                if tab.loading.is_none() {
                    if self.live && tab.title != frame.title {
                        crate::places::name(&frame.url, &frame.title);
                    }
                    tab.title = frame.title.clone();
                    tab.url = Some(frame.url.clone());
                }
                tab.frame = Some(frame);
                let max = (tab.height - vh).max(0.0);
                if tab.scroll > max {
                    tab.scroll = max;
                    self.send_view(i);
                }
                if active {
                    let title = self.tabs[i].title.clone();
                    if let Some(w) = &self.window {
                        w.set_title(&window_title(&title));
                    }
                }
            }
            Note::OpenTab(url) => {
                self.tabs.push(Tab::new(&self.wake));
                let k = self.tabs.len() - 1;
                self.load_tab(k, url, true);
            }
            Note::WheelUnhandled(dy) => {
                if active {
                    self.scroll_by(dy);
                }
            }
            Note::Link(link, cursor) => {
                self.tabs[i].link = link;
                if active && self.hover == Hit::Page {
                    let link = self.tabs[i].link.as_ref().map(|u| u.to_string());
                    if let Some(w) = &self.window {
                        w.set_cursor(cursor_icon(cursor));
                    }
                    self.status = link;
                }
            }
            Note::Navigate(url) => self.load_tab(i, url, true),
            Note::History(d) => self.go_tab(i, d as isize),
            Note::ScrollTo(y) => {
                let tab = &mut self.tabs[i];
                tab.scroll = y.clamp(0.0, (tab.height - vh).max(0.0));
                self.send_view(i);
            }
            Note::UrlChanged(url) => {
                // history.pushState: a new entry for the same document.
                let tab = &mut self.tabs[i];
                if tab.history.get(tab.hist_pos) != Some(&url) {
                    tab.history.truncate(tab.hist_pos + 1);
                    tab.history.push(url.clone());
                    tab.hist_pos = tab.history.len() - 1;
                }
                tab.url = Some(url);
                if active && !self.editing {
                    self.sync_address();
                }
            }
            Note::Reader(on) => {
                self.tabs[i].reader = on;
                if active && !on {
                    self.status = Some("There is no article on this page to show by itself".to_string());
                }
                self.redraw();
            }
            Note::Dev(tell) => self.dev_note(i, tell),
            Note::Found(at, of) => {
                self.tabs[i].found = (at, of);
                self.redraw();
            }
            Note::Spot(spot) => {
                self.tabs[i].editable = spot.editable;
                if let (true, Some(at)) = (active, self.spot_at.take()) {
                    self.spot_link = spot.link;
                    self.menu = None;
                    let st = menu::State { cut: spot.editable.field && spot.editable.picked, copy: spot.editable.picked, paste: spot.editable.field, ..self.state() };
                    self.open_at(menu::context(&st, spot.editable.field), at, true);
                }
            }
            // A tab's page is in no frame.
            Note::Up(_) => {}
            Note::KeyUnhandled(name) => {
                if active {
                    let page = vh * 0.9;
                    match name.as_str() {
                        "ArrowDown" => self.scroll_by(40.0),
                        "ArrowUp" => self.scroll_by(-40.0),
                        "PageDown" | " " => self.scroll_by(page),
                        "PageUp" => self.scroll_by(-page),
                        "Home" => self.scroll_by(-f32::MAX),
                        "End" => self.scroll_by(f32::MAX),
                        _ => {}
                    }
                }
            }
        }
        if active {
            self.redraw();
        }
    }

    /// Take in everything the page threads have sent. Returns whether there was anything.
    fn read_notes(&mut self) -> bool {
        let mut any = false;
        for i in 0..self.tabs.len() {
            let notes: Vec<Note> = self.tabs[i].remote.rx.try_iter().collect();
            for n in notes {
                any = true;
                self.note(i, n);
            }
        }
        any
    }

    fn go(&mut self, delta: isize) {
        self.go_tab(self.active, delta);
    }

    fn go_tab(&mut self, i: usize, delta: isize) {
        let tab = &mut self.tabs[i];
        let target = tab.hist_pos as isize + delta;
        if target >= 0 && (target as usize) < tab.history.len() {
            tab.hist_pos = target as usize;
            let url = tab.history[tab.hist_pos].clone();
            self.load_tab(i, url, false);
        }
    }

    fn reload(&mut self) {
        let tab = &self.tabs[self.active];
        if let Some(u) = tab.loading.as_ref().map(|l| l.url.clone()).or_else(|| tab.url.clone()) {
            tab.remote.send(Cmd::Again);
            self.load(u, false);
        }
    }

    /// Make a tab the one on show.
    fn show(&mut self, i: usize) {
        for (j, t) in self.tabs.iter().enumerate() {
            t.remote.send(Cmd::Visible(j == i));
        }
        self.active = i;
        self.send_view(i);
    }

    /// The modifier keys held, as page threads take them.
    fn held(&self) -> u32 {
        use crate::interact::{ALT, CTRL, SHIFT};
        let on = |b: bool, v: u32| if b { v } else { 0 };
        on(self.mods.shift_key(), SHIFT) | on(self.mods.control_key() || self.mods.super_key(), CTRL) | on(self.mods.alt_key(), ALT)
    }

    fn new_tab(&mut self) {
        self.tabs.push(Tab::new(&self.wake));
        self.show(self.tabs.len() - 1);
        self.load(Url::parse("about:blank").unwrap(), true);
        self.focus_address();
    }

    fn close_tab(&mut self, i: usize, el: &ActiveEventLoop) {
        if self.tabs.len() == 1 {
            el.exit();
            return;
        }
        // Dropping the tab ends its page thread.
        self.tabs.remove(i);
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.show(self.active);
        self.sync_address();
        self.redraw();
    }

    fn switch_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.show(i);
            self.sync_address();
            self.redraw();
        }
    }

    /// Show only the article of the page, or the whole page again.
    fn read(&mut self) {
        let tab = self.tab();
        if tab.reader {
            if let Some(url) = tab.url.clone() {
                self.load(url, false);
            }
        } else if tab.loading.is_none() {
            tab.load_id += 1;
            tab.remote.send(Cmd::Reader { id: tab.load_id });
        }
    }

    /// Mark the page as one to come back to, or take the mark off.
    fn mark(&mut self) {
        let tab = self.tab();
        if let Some(url) = tab.url.clone().filter(|u| u.as_str() != "about:blank") {
            tab.marked = crate::places::mark(&url, &tab.title);
        }
        self.redraw();
    }

    /// Open one of the browser's own pages in a tab of its own.
    fn open(&mut self, address: &str) {
        self.new_tab();
        self.load(Url::parse(address).unwrap(), true);
    }

    /// Look in the page for what the find bar holds, or go on to the next place or back to the last.
    fn seek(&mut self, step: i32) {
        let tab = self.tab();
        let text = tab.find.clone().unwrap_or_default();
        if text.is_empty() {
            tab.found = (0, 0);
        }
        tab.remote.send(Cmd::Find { text, step });
    }

    fn focus_address(&mut self) {
        self.editing = true;
        self.selected = !self.address.is_empty();
        self.redraw();
    }

    fn max_scroll(&self) -> f32 {
        let vh = self.viewport().1;
        (self.tabs[self.active].height - vh).max(0.0)
    }

    fn scroll_by(&mut self, dy: f32) {
        let max = self.max_scroll();
        let tab = self.tab();
        let s = (tab.scroll + dy).clamp(0.0, max);
        if s != tab.scroll {
            tab.scroll = s;
            // What is already painted moves at once; the page thread fills in the rest.
            self.send_view(self.active);
            self.redraw();
        }
    }

    fn submit_address(&mut self) {
        if let Some(rest) = self.hint.take() {
            self.address.push_str(&rest);
        }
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
        // The developer tools take the foot of the window: the page ends where they begin.
        let h = h - (self.dev_h() as u32).min(h);
        let (vw, vh) = (w as f32, (h as f32 - top).max(1.0));

        // Page: the frame its thread last painted. It may be for another scroll offset or size
        // (the thread is catching up, or busy): what overlaps is shown where it now belongs.
        self.send_view(self.active);
        let ps = self.page_scale(self.active);
        let tab = &self.tabs[self.active];
        self.canvas.fill_rect(0.0, top, vw, h as f32, if tab.frame.is_some() { Color::WHITE } else { PAPER });
        if tab.frame.is_none() {
            // Nothing to show yet: the mark, where the page will be.
            static MARK: std::sync::OnceLock<Option<(u32, u32, Vec<u8>)>> = std::sync::OnceLock::new();
            if let Some((iw, ih, rgba)) = MARK.get_or_init(|| crate::brand::swish().map(|i| (i.w, i.h, i.rgba))) {
                let side = (132.0 * s).min(vw * 0.5).min(vh * 0.5);
                self.canvas.image(&crate::layout::Image::new(*iw, *ih, rgba.clone()), (vw - side) / 2.0, top + (vh - side) * 0.4, side, side);
            }
        }
        if let Some(f) = &tab.frame {
            let dy = ((f.scroll - tab.scroll) * f.scale).round() as i64;
            let (cw, ch, first) = (self.canvas.w, h as i64, top as i64);
            let n = f.w.min(cw);
            for row in 0..f.h as i64 {
                let y = first + row + dy;
                if y < first || y >= ch {
                    continue;
                }
                let (dst, src) = (y as usize * cw, row as usize * f.w);
                self.canvas.px[dst..dst + n].copy_from_slice(&f.px[src..src + n]);
            }
            let height = tab.height * ps;
            if height > vh + 1.0 {
                let th = (vh * vh / height).max(28.0 * s);
                let ty = top + (vh - th) * tab.scroll * ps / (height - vh);
                rrect(&mut self.canvas, vw - 10.0 * s, ty + 3.0 * s, vw - 4.0 * s, ty + th - 3.0 * s, 3.0 * s, Color { r: 60, g: 62, b: 72, a: 255 });
            }
        }

        // Status bubble for the hovered link, or for what there is to tell for a few seconds.
        let notice = self.notice.as_ref().filter(|n| n.1.elapsed().as_secs() < 8).map(|n| n.0.clone());
        if let Some(status) = notice.or_else(|| self.status.clone()) {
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
        let bar_h = (menu::BAR_H * s).round();
        let tabs_h = bar_h + TABS_H * s;
        let tw = self.tab_width();
        self.canvas.fill_rect(0.0, 0.0, vw, tabs_h, INK);
        // The menu bar, along the top.
        let titles = self.titles();
        let open = self.menu.as_ref().and_then(|m| m.bar);
        for (i, (x0, x1)) in titles.iter().copied().enumerate() {
            let size_px = 12.5 * s;
            let on = open == Some(i);
            if on || self.hover == Hit::Menu(i) {
                rrect(&mut self.canvas, x0, 3.0 * s, x1, bar_h - 1.0 * s, 5.0 * s, INK_HOVER);
            }
            let ink = if on { Color::WHITE } else { INK_TEXT };
            self.canvas.text(&mut self.fonts, self.ui_font, size_px, x0 + 9.0 * s, (bar_h + 2.0 * s) / 2.0 + size_px * 0.36, menu::BAR[i].title, ink, 0.0);
        }
        // The window's own buttons, at the end of the top row.
        if OWN_FRAME {
            let full = self.window.as_ref().is_some_and(|w| w.is_maximized());
            for k in 0..3u8 {
                let x0 = vw - (3 - k) as f32 * WIN_W * s;
                let on = self.hover == Hit::Win(k);
                if on {
                    self.canvas.fill_rect(x0, 0.0, x0 + WIN_W * s, bar_h, if k == 2 { Color::rgb(214, 48, 49) } else { INK_HOVER });
                }
                let ink = if on { Color::WHITE } else { INK_TEXT };
                let (cx, cy, r, w) = ((x0 + WIN_W * s / 2.0).round(), (bar_h / 2.0).round(), 4.5 * s, (1.0 * s).max(1.0));
                match k {
                    0 => self.canvas.fill_rect(cx - r, cy, cx + r, cy + w, ink),
                    1 => {
                        // One square; two, one behind the other, while the window fills the screen.
                        let square = |c: &mut Canvas, x: f32, y: f32, r: f32| {
                            c.fill_rect(x - r, y - r, x + r, y - r + w, ink);
                            c.fill_rect(x - r, y + r - w, x + r, y + r, ink);
                            c.fill_rect(x - r, y - r, x - r + w, y + r, ink);
                            c.fill_rect(x + r - w, y - r, x + r, y + r, ink);
                        };
                        if full {
                            let d = 1.5 * s;
                            square(&mut self.canvas, cx + d, cy - d, r - d);
                            self.canvas.fill_rect(cx - r, cy - r + 2.0 * d, cx + r - 2.0 * d, cy + r, if on { INK_HOVER } else { INK });
                            square(&mut self.canvas, cx - d, cy + d, r - d);
                        } else {
                            square(&mut self.canvas, cx, cy, r);
                        }
                    }
                    _ => cross(&mut self.canvas, cx, cy, r, 1.2 * s, ink),
                }
            }
        }
        // A private session says so, at the end of the strip.
        if crate::ext::private() {
            let size_px = 11.5 * s;
            let lw = self.fonts.measure(self.ui_bold, size_px, "Private");
            let (x1, mid) = (vw - 10.0 * s, (bar_h + tabs_h) / 2.0);
            rrect(&mut self.canvas, x1 - lw - 18.0 * s, mid - 10.0 * s, x1, mid + 10.0 * s, 10.0 * s, EMBER);
            self.canvas.text(&mut self.fonts, self.ui_bold, size_px, x1 - lw - 9.0 * s, mid + size_px * 0.36, "Private", INK, 0.0);
        }
        for i in 0..self.tabs.len() {
            let (x0, x1) = (TAB_LEFT * s + i as f32 * tw, TAB_LEFT * s + (i + 1) as f32 * tw);
            let is_active = i == self.active;
            let hovered = matches!(self.hover, Hit::Tab(j) | Hit::TabClose(j) if j == i);
            let tab = &self.tabs[i];
            // A tab on its way somewhere is named for where it is going.
            let (title, host) = match tab.loading.as_ref().map(|l| &l.url).or(tab.url.as_ref()) {
                Some(u) => {
                    let host = u.host_str().unwrap_or("").trim_start_matches("www.").to_string();
                    let title = if tab.loading.is_none() && !tab.title.is_empty() { tab.title.clone() } else if !host.is_empty() { host.clone() } else { "New Tab".to_string() };
                    (title, host)
                }
                None => ("New Tab".to_string(), String::new()),
            };
            let c = &mut self.canvas;
            if is_active {
                tab_shape(c, x0, bar_h + 6.0 * s, x1, tabs_h, 9.0 * s, PAPER);
                // The ember cap: the one piece of colour in the chrome.
                rrect(c, x0 + 12.0 * s, bar_h + 6.0 * s, x1 - 12.0 * s, bar_h + 8.5 * s, 1.25 * s, EMBER);
            } else if hovered {
                rrect(c, x0 + 2.0 * s, bar_h + 8.0 * s, x1 - 2.0 * s, tabs_h - 4.0 * s, 7.0 * s, INK_HOVER);
            } else if i + 1 != self.active && i + 1 < self.tabs.len() {
                c.fill_rect(x1 - 0.5 * s, bar_h + 14.0 * s, x1 + 0.5 * s, tabs_h - 10.0 * s, INK_HOVER);
            }
            let cy = (bar_h + 6.0 * s + tabs_h) / 2.0 + 1.0 * s;
            // Site badge: a rounded square in the site's colour with its initial.
            let badge = if host.is_empty() { if is_active { FAINT } else { INK_HOVER } } else { site_color(&host) };
            let spin = self.tabs[i].loading.as_ref().filter(|l| l.url.as_str() != "about:blank").map(|l| l.since.elapsed().as_secs_f32());
            if let Some(t) = spin {
                // A page on its way: a turning arc where the badge will be.
                let from = t * 400.0;
                arc(c, x0 + 20.0 * s, cy, 6.5 * s, 0.0, 360.0, 2.0 * s, if is_active { RULE } else { INK_HOVER });
                arc(c, x0 + 20.0 * s, cy, 6.5 * s, from, from + 110.0, 2.0 * s, EMBER);
            } else {
                rrect(c, x0 + 12.0 * s, cy - 8.0 * s, x0 + 28.0 * s, cy + 8.0 * s, 4.5 * s, badge);
            }
            if let Some(ch) = host.chars().next().filter(|_| spin.is_none()) {
                let letter = ch.to_uppercase().to_string();
                let lw = self.fonts.measure(self.ui_bold, 11.0 * s, &letter);
                c.text(&mut self.fonts, self.ui_bold, 11.0 * s, x0 + 20.0 * s - lw / 2.0, cy + 4.0 * s, &letter, Color::WHITE, 0.0);
            }
            let closable = tw > 70.0 * s && (self.tabs.len() > 1 || i != 0);
            let text_end = if closable { x1 - 28.0 * s } else { x1 - 10.0 * s };
            let old = c.set_clip(x0 + 36.0 * s, bar_h, text_end, tabs_h);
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
            let cy = (bar_h + 6.0 * s + tabs_h) / 2.0 + 1.0 * s;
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
            if let Some(rest) = self.hint.clone().filter(|_| !self.selected) {
                let more = self.fonts.measure(self.ui_font, size_px, &rest);
                c.fill_rect(tx + width + 3.0 * s, fy0 + 5.0 * s, tx + width + more + 5.0 * s, fy1 - 5.0 * s, EMBER_TINT);
                c.text(&mut self.fonts, self.ui_font, size_px, tx + width + 3.0 * s, base, &rest, MUTED, 0.0);
            }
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
        // A ribbon at the end of the field: filled when the page is among the bookmarks.
        let tab = &self.tabs[self.active];
        if !self.editing && tab.url.as_ref().is_some_and(|u| u.as_str() != "about:blank") {
            let (cx, w, t, b) = (fx1 - 20.0 * s, 4.5 * s, mid - 7.0 * s, mid + 7.0 * s);
            let ribbon = |c: &mut Canvas, grow: f32, col: Color| {
                let (w, t, b) = (w + grow, t - grow, b + grow * 1.6);
                c.fill_poly(&[(cx - w, t), (cx, t), (cx, b - w), (cx - w, b)], col);
                c.fill_poly(&[(cx, t), (cx + w, t), (cx + w, b), (cx, b - w)], col);
            };
            if tab.marked {
                ribbon(c, 0.0, EMBER);
            } else {
                ribbon(c, 0.0, if hover == Hit::Mark { TEXT } else { MUTED });
                ribbon(c, -1.4 * s, if hover == Hit::Address || hover == Hit::Mark { PAPER_HOVER } else { FIELD });
            }
            if tab.reader {
                let size_px = 11.5 * s;
                let lw = self.fonts.measure(self.ui_bold, size_px, "Reader");
                let x1 = fx1 - if (tab.zoom - 1.0).abs() > 0.001 { 92.0 } else { 36.0 } * s;
                rrect(c, x1 - lw - 16.0 * s, mid - 10.0 * s, x1, mid + 10.0 * s, 10.0 * s, EMBER_TINT);
                c.text(&mut self.fonts, self.ui_bold, size_px, x1 - lw - 8.0 * s, mid + size_px * 0.36, "Reader", TEXT, 0.0);
            }
        }

        // How much the page is enlarged, while it is: a press brings it back to its own size.
        if !self.editing && (tab.zoom - 1.0).abs() > 0.001 {
            let label = format!("{}%", (tab.zoom * 100.0).round() as i32);
            let size_px = 11.5 * s;
            let lw = self.fonts.measure(self.ui_bold, size_px, &label);
            let (x0, x1) = (fx1 - 86.0 * s, fx1 - 36.0 * s);
            rrect(c, x0, mid - 10.0 * s, x1, mid + 10.0 * s, 10.0 * s, if hover == Hit::Zoom { EMBER } else { EMBER_TINT });
            c.text(&mut self.fonts, self.ui_bold, size_px, (x0 + x1 - lw) / 2.0, mid + size_px * 0.36, &label, TEXT, 0.0);
        }

        // A page on its way: a bar that sweeps along the bottom edge of the toolbar, and what we wait for.
        if let Some(l) = &self.tabs[self.active].loading {
            let t = l.since.elapsed().as_secs_f32();
            let phase = (t * 0.9).fract();
            let (len, y1) = (vw * 0.3, top + 1.5 * s);
            let x0 = phase * (vw + len) - len;
            c.fill_rect(0.0, y1 - 3.5 * s, vw, y1, EMBER_TINT);
            c.fill_rect(x0.max(0.0), y1 - 3.5 * s, (x0 + len).min(vw), y1, EMBER);
            if self.status.is_none() {
                let label = format!("{} {}…", l.stage, l.url.host_str().unwrap_or(""));
                let size_px = 12.0 * s;
                let tw = self.fonts.measure(self.ui_font, size_px, &label);
                let (bx1, by0) = (tw + 22.0 * s, h as f32 - 24.0 * s);
                tab_shape(c, -10.0 * s, by0, bx1, h as f32, 7.0 * s, INK);
                c.text(&mut self.fonts, self.ui_font, size_px, 10.0 * s, h as f32 - 8.0 * s, &label, Color::rgb(232, 233, 238), 0.0);
            }
        }

        // The find bar: what is looked for, and which of the places it shows at is in hand.
        let tab = &self.tabs[self.active];
        if let Some(text) = &tab.find {
            let (x1, y0) = (vw - 16.0 * s, top + 8.0 * s);
            let (x0, y1) = ((x1 - 320.0 * s).max(8.0 * s), y0 + 36.0 * s);
            rrect(c, x0 - 1.0 * s, y0 - 1.0 * s, x1 + 1.0 * s, y1 + 1.0 * s, 9.0 * s, if self.editing { RULE } else { EMBER });
            rrect(c, x0, y0, x1, y1, 8.0 * s, Color::WHITE);
            let size_px = 13.5 * s;
            let base = (y0 + y1) / 2.0 + size_px * 0.36;
            let count = match tab.found {
                _ if text.is_empty() => String::new(),
                (_, 0) => "No matches".to_string(),
                (at, of) => format!("{at} of {of}"),
            };
            let cw = self.fonts.measure(self.ui_font, size_px, &count);
            c.text(&mut self.fonts, self.ui_font, size_px, x1 - 12.0 * s - cw, base, &count, if tab.found.1 == 0 { EMBER } else { MUTED }, 0.0);
            let old = c.set_clip(x0, y0, x1 - 20.0 * s - cw, y1);
            if text.is_empty() {
                c.text(&mut self.fonts, self.ui_font, size_px, x0 + 12.0 * s, base, "Find in page", FAINT, 0.0);
            } else {
                c.text(&mut self.fonts, self.ui_font, size_px, x0 + 12.0 * s, base, text, TEXT, 0.0);
            }
            if !self.editing {
                let tw = self.fonts.measure(self.ui_font, size_px, text);
                c.fill_rect(x0 + 13.0 * s + tw, y0 + 9.0 * s, x0 + 13.0 * s + tw + (1.5 * s).max(1.0), y1 - 9.0 * s, EMBER);
            }
            c.restore_clip(old);
        }
        self.dev_draw();

        // The open menu, over everything.
        if let Some(p) = self.panel() {
            let st = self.state();
            let (rows, at) = self.menu.as_ref().map(|m| (m.rows.clone(), m.at)).unwrap_or_default();
            let (font, size_px) = (self.ui_font, 13.0 * s);
            let c = &mut self.canvas;
            for k in 0..5 {
                let k = k as f32 * s;
                c.fill_rect(p.x0 - k, p.y0 - k + 3.0 * s, p.x1 + k, p.y1 + k + 3.0 * s, Color { r: 0, g: 0, b: 0, a: 9 });
            }
            rrect(c, p.x0 - 1.0, p.y0 - 1.0, p.x1 + 1.0, p.y1 + 1.0, 8.0 * s, FAINT);
            rrect(c, p.x0, p.y0, p.x1, p.y1, 7.0 * s, Color::WHITE);
            for (i, row) in rows.iter().enumerate() {
                let (top, bottom) = p.rows[i];
                let Some(act) = row else {
                    let y = ((top + bottom) / 2.0).round();
                    c.fill_rect(p.x0 + 10.0 * s, y, p.x1 - 10.0 * s, y + s.max(1.0), RULE);
                    continue;
                };
                let able = act.enabled(&st);
                if at == Some(i) && able {
                    rrect(c, p.x0 + 5.0 * s, top + 1.0 * s, p.x1 - 5.0 * s, bottom - 1.0 * s, 5.0 * s, EMBER_TINT);
                }
                let base = (top + bottom) / 2.0 + size_px * 0.36;
                c.text(&mut self.fonts, font, size_px, p.x0 + 14.0 * s, base, act.label(&st), if able { TEXT } else { FAINT }, 0.0);
                let keys = act.keys();
                let kw = self.fonts.measure(font, size_px, keys);
                c.text(&mut self.fonts, font, size_px, p.x1 - 14.0 * s - kw, base, keys, if able { MUTED } else { FAINT }, 0.0);
            }
        }
    }
}

/// The part of the window a page has, as the page sees it: its width and height in CSS pixels,
/// and how many of the window's pixels one of those covers. A page shown larger has fewer CSS
/// pixels to lay itself out in, so its lines are broken anew rather than cut off.
pub(crate) fn page_view(px: (f32, f32), scale: f32, zoom: f32) -> (f32, f32, f32) {
    let s = scale * zoom;
    (px.0 / s, px.1.max(1.0) / s, s)
}

/// Ask the user for a file with the system's own chooser, by way of a helper every system has.
/// `None` if there is no such helper; `Some(None)` if the user chose nothing.
fn choose_file() -> Chosen {
    use std::process::{Command, Stdio};
    let mut tries: Vec<Command> = Vec::new();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; \
            $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = 'Open file'; \
            $d.Filter = 'Pages and pictures|*.html;*.htm;*.xhtml;*.svg;*.txt;*.png;*.jpg;*.jpeg;*.gif;*.webp|All files|*.*'; \
            $f = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }; \
            if ($d.ShowDialog($f) -eq 'OK') { [Console]::Out.Write($d.FileName) }";
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script]);
        // No console window of its own.
        c.creation_flags(0x0800_0000);
        tries.push(c);
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = Command::new("osascript");
        c.args(["-e", "POSIX path of (choose file with prompt \"Open file\")"]);
        tries.push(c);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut c = Command::new("zenity");
        c.args(["--file-selection", "--title=Open file"]);
        tries.push(c);
        let mut c = Command::new("kdialog");
        c.args(["--getopenfilename"]);
        tries.push(c);
    }
    for mut c in tries {
        if let Ok(out) = c.stdin(Stdio::null()).stderr(Stdio::null()).output() {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            return Some((!path.is_empty()).then(|| path.into()));
        }
    }
    None
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_decorations(!OWN_FRAME)
            .with_title(window_title(""))
            .with_window_icon(crate::brand::icon().and_then(|(w, h, rgba)| winit::window::Icon::from_rgba(rgba, w, h).ok()))
            .with_inner_size(LogicalSize::new(self.size.0, self.size.1 + (menu::BAR_H + TABS_H + TOOL_H) as u32))
            .with_min_inner_size(LogicalSize::new(420, 260));
        // Without a bar of the system's, the window still casts its shadow.
        #[cfg(windows)]
        let attrs = winit::platform::windows::WindowAttributesExtWindows::with_undecorated_shadow(attrs, true);
        let window = Rc::new(el.create_window(attrs).expect("failed to create window"));
        let context = softbuffer::Context::new(window.clone()).expect("failed to create display context");
        self.surface = Some(softbuffer::Surface::new(&context, window.clone()).expect("failed to create surface"));
        let size = window.inner_size();
        self.scale = window.scale_factor() as f32;
        self.canvas = Canvas::new(size.width.max(1) as usize, size.height.max(1) as usize);
        self.window = Some(window);
        let url = self.initial.clone();
        self.load(url, true);
        self.dev_begin(false);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // The developer tools see what happens first, and keep what is theirs.
        if self.dev_event(&event) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor as f32;
                self.redraw();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::Focused(false) => {
                self.alt_alone = false;
                self.close_menu();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.alt_alone = false;
                self.close_menu();
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 100.0,
                    MouseScrollDelta::PixelDelta(p) => -p.y as f32,
                };
                if self.mods.control_key() {
                    self.zoom(if dy < 0.0 { 1 } else { -1 });
                } else if self.hover == Hit::Page {
                    let at = self.on_page();
                    self.tabs[self.active].remote.send(Cmd::Wheel(at.0, at.1, dy));
                } else {
                    self.scroll_by(dy);
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.tabs[self.active].remote.send(Cmd::Leave);
                if self.hover != Hit::None || self.status.is_some() {
                    self.hover = Hit::None;
                    self.status = None;
                    self.redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                if self.menu.is_some() {
                    return self.menu_hover();
                }
                let hit = self.hit(self.cursor.0, self.cursor.1);
                let at = self.on_page();
                let tab = &mut self.tabs[self.active];
                if hit == Hit::Page || self.pressing {
                    // The page thread answers with the link there, if any.
                    tab.remote.send(Cmd::Hover(at.0, at.1));
                } else {
                    if self.hover == Hit::Page {
                        tab.remote.send(Cmd::Leave);
                    }
                    tab.link = None;
                }
                let link = tab.link.clone();
                let status = link.as_ref().map(|u| u.to_string());
                if let Some(w) = &self.window {
                    // Over the page, the page thread says what the pointer looks like.
                    if hit != Hit::Page {
                        w.set_cursor(match hit {
                            Hit::Address => CursorIcon::Text,
                            Hit::Edge(k) => EDGES[k as usize].1,
                            _ => CursorIcon::Default,
                        });
                    }
                }
                if hit != self.hover || status != self.status {
                    self.hover = hit;
                    self.status = status;
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
                self.alt_alone = false;
                if self.menu.is_some() {
                    if let Some(act) = self.menu_press(button) {
                        self.run(act, el);
                    }
                    return;
                }
                let hit = self.hit(self.cursor.0, self.cursor.1);
                match (button, hit) {
                    (MouseButton::Left, Hit::Menu(i)) => self.open_menu(i, false),
                    (MouseButton::Left, Hit::Win(2)) => el.exit(),
                    (MouseButton::Left, Hit::Win(k)) => {
                        if let Some(w) = &self.window {
                            if k == 0 { w.set_minimized(true) } else { w.set_maximized(!w.is_maximized()) }
                        }
                        self.hover = Hit::None;
                        self.redraw();
                    }
                    (MouseButton::Left, Hit::Edge(k)) => {
                        if let Some(w) = &self.window {
                            let _ = w.drag_resize_window(EDGES[k as usize].0);
                        }
                    }
                    (MouseButton::Left, Hit::Drag) => {
                        // Twice in the same place fills the screen with the window, or stops filling it; once moves it.
                        let now = std::time::Instant::now();
                        let again = self.last_drag.is_some_and(|(t, p)| now - t < std::time::Duration::from_millis(500) && (p.0 - self.cursor.0).abs() < 4.0 && (p.1 - self.cursor.1).abs() < 4.0);
                        self.last_drag = if again { None } else { Some((now, self.cursor)) };
                        if let Some(w) = &self.window {
                            if again { w.set_maximized(!w.is_maximized()) } else { let _ = w.drag_window(); }
                        }
                        self.redraw();
                    }
                    (MouseButton::Left, Hit::Zoom) => self.run(Act::ZoomReset, el),
                    // The other button opens a menu for the place: the page says what is there first.
                    (MouseButton::Right, Hit::Page) => {
                        if self.editing {
                            self.sync_address();
                        }
                        let at = self.on_page();
                        self.spot_at = Some(self.cursor);
                        self.tabs[self.active].remote.send(Cmd::Spot(at.0, at.1));
                    }
                    (MouseButton::Right, Hit::Address) => {
                        if !self.editing {
                            self.focus_address();
                        }
                        self.spot_link = None;
                        self.open_at(menu::line_context(), self.cursor, false);
                    }
                    (MouseButton::Left, Hit::Tab(i)) => self.switch_tab(i),
                    (MouseButton::Left, Hit::TabClose(i)) | (MouseButton::Middle, Hit::Tab(i)) | (MouseButton::Middle, Hit::TabClose(i)) => self.close_tab(i, el),
                    (MouseButton::Left, Hit::NewTab) => self.new_tab(),
                    (MouseButton::Left, Hit::Back) | (MouseButton::Back, _) => self.go(-1),
                    (MouseButton::Left, Hit::Forward) | (MouseButton::Forward, _) => self.go(1),
                    (MouseButton::Left, Hit::Reload) => self.reload(),
                    (MouseButton::Left, Hit::Mark) => self.mark(),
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
                        let at = self.on_page();
                        // The page's scripts see the click first; a link is followed if they let it be.
                        let now = std::time::Instant::now();
                        let again = self.last_press.is_some_and(|(t, p, _)| now - t < std::time::Duration::from_millis(500) && (p.0 - at.0).abs() < 4.0 && (p.1 - at.1).abs() < 4.0);
                        let clicks = if again { self.last_press.map_or(1, |p| p.2 + 1) } else { 1 };
                        self.last_press = Some((now, at, clicks));
                        self.pressing = true;
                        let cmd = if self.mods.control_key() { Cmd::OpenAside(at.0, at.1) } else { Cmd::Press { x: at.0, y: at.1, clicks } };
                        self.tabs[self.active].remote.send(cmd);
                        self.redraw();
                    }
                    (MouseButton::Middle, Hit::Page) => {
                        let at = self.on_page();
                        self.tabs[self.active].remote.send(Cmd::OpenAside(at.0, at.1));
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } if self.pressing => {
                self.pressing = false;
                let (x, y) = self.on_page();
                let clicks = self.last_press.map_or(1, |p| p.2);
                self.tabs[self.active].remote.send(Cmd::Release { x, y, clicks });
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let ctrl = self.mods.control_key() || self.mods.super_key();
                let alt = self.mods.alt_key();
                let finding = !self.editing && self.tabs[self.active].find.is_some();
                let shift = self.mods.shift_key();
                let onward = if shift { -1 } else { 1 };
                let (used, chosen) = self.menu_key(&event.logical_key, event.repeat);
                if let Some(act) = chosen {
                    self.run(act, el);
                }
                if used {
                    self.redraw();
                    return;
                }
                // What the keys do, the menus do too: both go by way of `run`.
                match &event.logical_key {
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("f") => self.run(Act::Find, el),
                    // In the address or the find bar; in the page, its own handling of the keys does the same.
                    Key::Character(c) if ctrl && !alt && !shift && (self.editing || finding) && Edit::of(c).is_some() => {
                        if let Some(what) = Edit::of(c) {
                            self.edit(what);
                        }
                    }
                    Key::Named(NamedKey::Escape) if finding => {
                        self.tab().find = None;
                        self.seek(0);
                    }
                    Key::Named(NamedKey::Enter | NamedKey::F3) if finding => self.seek(onward),
                    Key::Character(c) if ctrl && finding && c.eq_ignore_ascii_case("g") => self.seek(onward),
                    Key::Named(NamedKey::Backspace) if finding => {
                        self.tab().find.as_mut().map(|t| t.pop());
                        self.seek(0);
                    }
                    Key::Named(NamedKey::Enter) if self.editing => self.submit_address(),
                    Key::Named(NamedKey::Escape) if self.editing => self.sync_address(),
                    Key::Named(NamedKey::Backspace) if self.editing => {
                        // The first press only turns down what was offered.
                        if self.hint.take().is_some() {
                            self.redraw();
                            return;
                        }
                        if self.selected {
                            self.address.clear();
                        } else {
                            self.address.pop();
                        }
                        self.selected = false;
                    }
                    Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::ArrowRight) | Key::Named(NamedKey::End) | Key::Named(NamedKey::Home) if self.editing && !alt => self.selected = false,
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("l") => self.focus_address(),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("n") => self.run(if shift { Act::NewPrivate } else { Act::NewWindow }, el),
                    Key::Character(c) if ctrl && shift && c.eq_ignore_ascii_case("p") => self.run(Act::NewPrivate, el),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("d") => self.run(Act::Mark, el),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("h") => self.run(Act::History, el),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("j") => self.open("about:downloads"),
                    Key::Character(c) if ctrl && shift && c.eq_ignore_ascii_case("o") => self.run(Act::Bookmarks, el),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("o") => self.run(Act::OpenFile, el),
                    Key::Named(NamedKey::Delete) if ctrl && shift => self.run(Act::ClearHistory, el),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("t") => self.run(Act::NewTab, el),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("w") => self.run(Act::CloseTab, el),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("r") => self.run(Act::Reload, el),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("q") => self.run(Act::Quit, el),
                    Key::Character(c) if ctrl && matches!(c.as_str(), "+" | "=") => self.run(Act::ZoomIn, el),
                    Key::Character(c) if ctrl && matches!(c.as_str(), "-" | "_") => self.run(Act::ZoomOut, el),
                    Key::Character(c) if ctrl && c == "0" => self.run(Act::ZoomReset, el),
                    Key::Named(NamedKey::Tab) if ctrl => {
                        let n = self.tabs.len();
                        self.switch_tab(if self.mods.shift_key() { (self.active + n - 1) % n } else { (self.active + 1) % n });
                    }
                    Key::Named(NamedKey::F5) => self.run(Act::Reload, el),
                    Key::Named(NamedKey::F9) => self.run(Act::Reader, el),
                    Key::Named(NamedKey::F1) => self.run(Act::Help, el),
                    Key::Named(NamedKey::ArrowLeft) if alt => self.run(Act::Back, el),
                    Key::Named(NamedKey::ArrowRight) if alt => self.run(Act::Forward, el),
                    _ if finding && !ctrl && !alt && event.text.as_ref().is_some_and(|t| t.chars().any(|c| !c.is_control())) => {
                        let typed: String = event.text.as_ref().unwrap().chars().filter(|c| !c.is_control()).collect();
                        self.tab().find.as_mut().unwrap().push_str(&typed);
                        self.seek(0);
                    }
                    _ if self.editing => {
                        if let Some(t) = &event.text {
                            let typed: String = t.chars().filter(|c| !c.is_control()).collect();
                            if !ctrl && !typed.is_empty() {
                                if self.selected {
                                    self.address.clear();
                                    self.selected = false;
                                }
                                self.address.push_str(&typed);
                                // A place gone to before that begins so is offered: Enter takes it.
                                self.hint = crate::places::complete(&self.address).and_then(|whole| {
                                    let bare = self.address.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
                                    whole.strip_prefix(bare).filter(|rest| !rest.is_empty()).map(str::to_string)
                                });
                            }
                        }
                    }
                    // Keys go to the page first; what it leaves alone comes back for the window to act on.
                    k => {
                        let text = event.text.as_ref().map(|t| t.to_string()).unwrap_or_default();
                        let mods = self.held();
                        self.tabs[self.active].remote.send(Cmd::Key { name: key_name(k), text, mods, down: true });
                    }
                }
                self.redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if matches!(event.logical_key, Key::Named(NamedKey::Alt)) => self.alt_released(),
            WindowEvent::KeyboardInput { event, .. } if !self.editing && self.menu.is_none() => {
                self.tabs[self.active].remote.send(Cmd::Key { name: key_name(&event.logical_key), text: String::new(), mods: self.held(), down: false });
            }
            _ => {}
        }
    }

    /// Between window events: take in what the page threads sent. They wake the window when
    /// they have something; while a page is on its way the progress bar keeps moving.
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.read_notes();
        self.files_chosen();
        if self.tabs.iter().any(|t| t.loading.is_some()) {
            if self.tabs[self.active].loading.is_some() {
                self.redraw();
            }
            el.set_control_flow(ControlFlow::WaitUntil(std::time::Instant::now() + std::time::Duration::from_millis(16)));
        } else {
            el.set_control_flow(ControlFlow::Wait);
        }
    }
}

/// What the window is called: the page's title, and whether the session is private.
fn window_title(page: &str) -> String {
    let name = if crate::ext::private() { "Swish (private)" } else { "Swish" };
    if page.is_empty() { name.to_string() } else { format!("{page} - {name}") }
}

/// Open another window: a browser of its own, private if asked.
fn new_window(private: bool) {
    if let Ok(exe) = std::env::current_exe() {
        let mut cmd = std::process::Command::new(exe);
        if private {
            cmd.arg("--private");
        }
        if let Err(e) = cmd.spawn() {
            eprintln!("error: no new window: {e}");
        }
    }
}

fn cursor_icon(c: crate::css::Cursor) -> CursorIcon {
    use crate::css::Cursor as C;
    match c {
        C::Pointer => CursorIcon::Pointer,
        C::Text => CursorIcon::Text,
        C::VerticalText => CursorIcon::VerticalText,
        C::Help => CursorIcon::Help,
        C::Progress => CursorIcon::Progress,
        C::Wait => CursorIcon::Wait,
        C::Cell => CursorIcon::Cell,
        C::Crosshair => CursorIcon::Crosshair,
        C::Move => CursorIcon::Move,
        C::NoDrop => CursorIcon::NoDrop,
        C::NotAllowed => CursorIcon::NotAllowed,
        C::Grab => CursorIcon::Grab,
        C::Grabbing => CursorIcon::Grabbing,
        C::EwResize | C::EResize | C::WResize => CursorIcon::EwResize,
        C::NsResize | C::NResize | C::SResize => CursorIcon::NsResize,
        C::NeswResize | C::NeResize | C::SwResize => CursorIcon::NeswResize,
        C::NwseResize | C::NwResize | C::SeResize => CursorIcon::NwseResize,
        C::ColResize => CursorIcon::ColResize,
        C::RowResize => CursorIcon::RowResize,
        C::AllScroll => CursorIcon::AllScroll,
        C::ZoomIn => CursorIcon::ZoomIn,
        C::ZoomOut => CursorIcon::ZoomOut,
        _ => CursorIcon::Default,
    }
}

fn key_name(k: &Key) -> String {
    match k {
        Key::Character(c) => c.to_string(),
        Key::Named(NamedKey::Space) => " ".to_string(),
        Key::Named(n) => format!("{n:?}"),
        _ => "Unidentified".to_string(),
    }
}

fn new_app(url: Url, size: (u32, u32), wake: Wake, live: bool) -> App {
    let mut fonts = Fonts::new();
    let ui_font = fonts.resolve(&["sans-serif".to_string()], 400, false);
    let ui_bold = fonts.resolve(&["sans-serif".to_string()], 700, false);
    App {
        window: None,
        surface: None,
        fonts,
        tabs: vec![Tab::new(&wake)],
        wake,
        live,
        active: 0,
        canvas: Canvas::new(1, 1),
        initial: url,
        size,
        address: String::new(),
        editing: false,
        hint: None,
        selected: false,
        mods: ModifiersState::empty(),
        cursor: (0.0, 0.0),
        last_press: None,
        last_drag: None,
        pressing: false,
        hover: Hit::None,
        status: None,
        notice: None,
        scale: 1.0,
        ui_font,
        ui_bold,
        menu: None,
        alt_alone: false,
        spot_at: None,
        spot_link: None,
        clip: String::new(),
        choosing: false,
        files: std::sync::mpsc::channel(),
    }
}

pub fn run(url: Url, size: (u32, u32), zoom: f32) {
    let event_loop = EventLoop::<()>::with_user_event().build().expect("failed to create event loop");
    let proxy = event_loop.create_proxy();
    let wake: Wake = std::sync::Arc::new(move || {
        let _ = proxy.send_event(());
    });
    let mut app = new_app(url, size, wake, true);
    app.tabs[0].zoom = zoom;
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("error: {e}");
    }
}

/// Render the window, chrome included, without opening it: one tab per URL, the first one active,
/// its page shown at `zoom` times its size, and with the menu of that name open if one is asked for.
pub fn snapshot(urls: &[Url], size: (u32, u32), scale: f32, zoom: f32, open: Option<&str>) -> Canvas {
    let mut app = new_app(urls[0].clone(), size, std::sync::Arc::new(|| {}), false);
    app.scale = scale;
    app.tabs[0].zoom = zoom;
    let (w, h) = (size.0, size.1 + ((menu::BAR_H + TABS_H + TOOL_H) * scale) as u32);
    app.canvas = Canvas::new(w as usize, h as usize);
    for (i, u) in urls.iter().enumerate() {
        if i > 0 {
            app.tabs.push(Tab::new(&app.wake));
        }
        app.active = i;
        app.load(u.clone(), true);
        // Nothing is on screen to keep alive: wait for the page and its first frame.
        while app.tabs[i].loading.is_some() || app.tabs[i].frame.is_none() {
            let Ok(note) = app.tabs[i].remote.rx.recv() else { break };
            app.note(i, note);
        }
    }
    app.active = 0;
    app.sync_address();
    app.dev_begin(true);
    match open.map(|name| (name, menu::BAR.iter().position(|m| m.title.eq_ignore_ascii_case(name)))) {
        Some((_, Some(i))) => app.open_menu(i, true),
        Some((name, None)) if name.eq_ignore_ascii_case("page") => {
            let rows = menu::context(&app.state(), false);
            app.open_at(rows, (w as f32 * 0.4, app.chrome() + 60.0 * scale), true);
        }
        _ => {}
    }
    app.render(w, h);
    app.hover = Hit::None;
    std::mem::replace(&mut app.canvas, Canvas::new(1, 1))
}

/// A window that is not on any screen, for trying what the mouse and keyboard do to the menus.
#[cfg(test)]
pub(crate) struct Probe(App);

#[cfg(test)]
impl Probe {
    pub fn new() -> Probe {
        let mut app = new_app(Url::parse("about:blank").unwrap(), (800, 600), std::sync::Arc::new(|| {}), false);
        app.canvas = Canvas::new(800, 600 + (menu::BAR_H + TABS_H + TOOL_H) as usize);
        Probe(app)
    }

    /// Press a key: one of winit's names for it, or the letter it types; `alt` if Alt is held.
    /// Answers what the menus made of it: whether they used it up, and what was chosen with it.
    pub fn key(&mut self, name: &str, alt: bool) -> (bool, Option<Act>) {
        let key = match name {
            "Alt" => Key::Named(NamedKey::Alt),
            "F10" => Key::Named(NamedKey::F10),
            "Escape" => Key::Named(NamedKey::Escape),
            "Enter" => Key::Named(NamedKey::Enter),
            "ArrowDown" => Key::Named(NamedKey::ArrowDown),
            "ArrowUp" => Key::Named(NamedKey::ArrowUp),
            "ArrowLeft" => Key::Named(NamedKey::ArrowLeft),
            "ArrowRight" => Key::Named(NamedKey::ArrowRight),
            "Home" => Key::Named(NamedKey::Home),
            "End" => Key::Named(NamedKey::End),
            c => Key::Character(c.into()),
        };
        self.0.mods = if alt { ModifiersState::ALT } else { ModifiersState::empty() };
        self.0.menu_key(&key, false)
    }

    /// Let go of Alt.
    pub fn alt_up(&mut self) {
        self.0.mods = ModifiersState::empty();
        self.0.alt_released();
    }

    /// Move the pointer, as the window does while a menu is open.
    pub fn point(&mut self, x: f32, y: f32) {
        self.0.cursor = (x, y);
        if self.0.menu.is_some() {
            self.0.menu_hover();
        }
    }

    /// Press the main button where the pointer is. Answers what was chosen.
    pub fn press(&mut self) -> Option<Act> {
        let (x, y) = self.0.cursor;
        if self.0.menu.is_some() {
            return self.0.menu_press(MouseButton::Left);
        }
        if let Hit::Menu(i) = self.0.hit(x, y) {
            self.0.open_menu(i, false);
        }
        None
    }

    /// The menu that is open (which of the bar's, if it is one of them) and the entry in hand.
    pub fn open(&self) -> Option<(Option<usize>, Option<Act>)> {
        self.0.menu.as_ref().map(|m| (m.bar, m.at.and_then(|a| m.rows[a])))
    }

    /// The middle of a title of the bar.
    pub fn title(&mut self, i: usize) -> (f32, f32) {
        let t = self.0.titles()[i];
        ((t.0 + t.1) / 2.0, menu::BAR_H / 2.0)
    }

    /// The middle of an entry of the open menu.
    pub fn entry(&mut self, act: Act) -> (f32, f32) {
        let p = self.0.panel().unwrap();
        let i = self.0.menu.as_ref().unwrap().rows.iter().position(|r| *r == Some(act)).unwrap();
        ((p.x0 + p.x1) / 2.0, (p.rows[i].0 + p.rows[i].1) / 2.0)
    }

    /// Open the menu for a place on the page, as when the page has said what is there.
    pub fn spot(&mut self, at: (f32, f32), spot: crate::interact::Spot) {
        self.0.spot_at = Some(at);
        self.0.note(0, Note::Spot(spot));
    }

    /// Type into the address field, then cut, copy, paste or select all there.
    pub fn address(&mut self, text: &str, what: &[Edit]) -> (String, bool) {
        self.0.address = text.to_string();
        (self.0.editing, self.0.selected) = (true, false);
        for w in what {
            self.0.edit(*w);
        }
        (self.0.address.clone(), self.0.selected)
    }

    pub fn state(&self) -> menu::State {
        self.0.state()
    }

    /// As if the tab had been to two places and come back to the first.
    pub fn been_about(&mut self) {
        let tab = self.0.tab();
        tab.history = vec![Url::parse("https://a.example/").unwrap(), Url::parse("https://b.example/").unwrap()];
        tab.hist_pos = 0;
        tab.url = Some(tab.history[0].clone());
    }
}
