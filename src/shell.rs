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

mod apps;
mod bar;
mod blink;
mod chooser;
mod context;
#[cfg(not(test))]
pub(crate) use context::ask as ask_where;
pub(crate) use chooser::{choose_file, choose_folder};
mod dev;
mod dialogs;
mod findbar;
mod ime;
mod omnibox;
mod prefs;
mod session;
mod stop;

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
    /// The mark that says the site can be kept as an app.
    Keep,
    /// The menu of an app's window.
    AppMenu,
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
    /// A part of the bookmarks bar, of a list or the bubble of the places, or of what the address field offers.
    Place(bar::At),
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
pub(crate) type Chosen = Option<Option<std::path::PathBuf>>;
/// The same of any number of files.
type Given = Option<Vec<std::path::PathBuf>>;
/// The page that asked, if one did, and its address if it was for a folder.
type Asker = Option<(std::sync::mpsc::Sender<Cmd>, Option<Url>)>;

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
    /// The page is there, but waits for more that belongs to it: pages in its frames, or fonts.
    filling: bool,
    /// When the last load was over, if the pointer was on the button that stopped it until then.
    ended: Option<std::time::Instant>,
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
    find: Option<findbar::Bar>,
    /// What was last looked for in the tab.
    sought: String,
    /// The page is among the bookmarks.
    marked: bool,
    /// Only the article of the page is shown.
    reader: bool,
    /// Which of the places it shows at is in hand (from one), and how many there are.
    found: (usize, usize),
    /// What the page has for the Edit menu to act on, as of its last frame.
    editable: Editable,
    /// The page can print itself.
    prints: bool,
    /// The developer tools, while they show.
    dev: Option<Box<dev::Panel>>,
    /// The page can be kept as an app.
    offer: Option<Rc<crate::apps::Offer>>,
    /// The page at this address waits for the user to say whether it may use the microphone.
    would_listen: Option<Url>,
    /// The microphone is on for the page.
    listening: bool,
    /// What the page asks the user, and waits to hear.
    dialog: Option<Box<dialogs::Dialog>>,
    /// What is kept of each place of `history` besides its address.
    trail: session::Trail,
}

impl Tab {
    fn new(wake: &Wake) -> Tab {
        let wake = wake.clone();
        Tab::on(crate::tabhost::spawn(move || wake()))
    }

    fn on(remote: Remote) -> Tab {
        Tab { remote, loading: None, filling: false, ended: None, load_id: 0, frame: None, title: String::new(), url: None, height: 0.0, link: None, scroll: 0.0, sent: (0.0, 0.0, 0.0, 0.0),
            zoom: crate::settings::zoom(), history: Vec::new(), hist_pos: 0, find: None, sought: String::new(), found: (0, 0), marked: false, reader: false, editable: Editable::default(), prints: false, dev: None, offer: None, would_listen: None, listening: false, dialog: None, trail: Default::default() }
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
    /// Where in the window a menu was asked for on the page; it opens there once the page has said what is at the place.
    spot_at: Option<(f32, f32)>,
    /// What the page said is there.
    spot: crate::interact::Spot,
    aside: context::Aside,
    /// What was last copied here, for when the system has no clipboard.
    clip: String,
    /// The user is being asked for a file to open; the answer comes here.
    choosing: bool,
    files: (std::sync::mpsc::Sender<(Asker, Given)>, std::sync::mpsc::Receiver<(Asker, Given)>),
    /// Folders that were gone through, for the user to be asked about.
    folders: (std::sync::mpsc::Sender<chooser::Folder>, std::sync::mpsc::Receiver<chooser::Folder>),
    /// Files are held over the window; and those just let go over it.
    dragging: bool,
    dropped: Vec<std::path::PathBuf>,
    /// The caret as the window shows it, when it last had reason to show, and whether it does now.
    caret: Option<crate::caret::Caret>,
    caret_from: std::time::Instant,
    caret_on: bool,
    /// The system's input method, for text that is put together before it is typed.
    ime: ime::Method,
    /// The window is the one in front.
    focused: bool,
    /// The bookmarks bar, the lists and the bubble of the places, and the editing of the address.
    places: bar::Places,
    /// The window written down as it changes, and brought back.
    session: session::Session,
    /// The settings as this window last saw them.
    prefs: prefs::Prefs,
    /// The app whose window this is.
    app: Option<crate::apps::App>,
    /// The user is being asked whether to keep a site as an app.
    asking: Option<apps::Asking>,
    /// What would have been started, and where apps are kept.
    #[cfg(test)]
    launched: Vec<String>,
    #[cfg(test)]
    home: Option<std::path::PathBuf>,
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
        ((apps::chrome_h(self.app.is_some()) + self.bar_h()) * self.scale).round()
    }

    fn viewport(&self) -> (f32, f32) {
        let v = self.view_of(self.active);
        (v.0, v.1)
    }

    /// The size a tab's page is shown at and its scale (see `page_view`), or those the developer tools give it:
    /// then as large as asked for, and drawn smaller if there is not the room.
    fn view_of(&self, i: usize) -> (f32, f32, f32) {
        let px = (self.canvas.w as f32, (self.canvas.h as f32 - self.chrome() - if i == self.active { self.dev_h() } else { 0.0 }).max(1.0));
        match self.dev_room(i) {
            Some((w, h)) => (w, h, (self.scale * self.tabs[i].zoom).min(px.0 / w).min(px.1 / h)),
            None => page_view(px, self.scale, self.tabs[i].zoom),
        }
    }

    /// Window pixels per CSS pixel in a tab: the display's scale times the tab's zoom.
    fn page_scale(&self, i: usize) -> f32 {
        if self.dev_room(i).is_some() { self.view_of(i).2 } else { self.scale * self.tabs[i].zoom }
    }

    /// The point of the document under the pointer.
    fn on_page(&self) -> (f32, f32) {
        let s = self.page_scale(self.active);
        (self.cursor.0 / s, (self.cursor.1 - self.chrome()) / s + self.tabs[self.active].scroll)
    }

    /// Zoom the page in (`by` > 0), out, or back to its own size (0).
    fn zoom(&mut self, by: i32) {
        let tab = self.tab();
        tab.zoom = if by == 0 { crate::settings::zoom() } else { menu::zoomed(tab.zoom, by) };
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
            let picked = self.address_picked();
            (picked, picked, true)
        } else if let (false, Some(b)) = (on_page, tab.find.as_ref().filter(|b| b.focus)) {
            (b.line.picked(), b.line.picked(), true)
        } else if let (false, Some(picked)) = (on_page, self.dialog_typing()) {
            (picked, picked, true)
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
            bar: self.places.shown,
            app: tab.offer.is_some(),
            prints: tab.prints,
            busy: tab.busy(),
            continues: self.session.continues,
            ..self.spot_state()
        }
    }

    fn open_menu(&mut self, i: usize, first: bool) {
        if self.app.is_some() {
            return self.open_app_menu();
        }
        let x = self.titles()[i].0;
        self.spot = Default::default();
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
        // An entry that opens a list beside the menu leaves the menu open.
        if self.sub_open(act, true) {
            return None;
        }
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

    /// Do what a menu entry, or the key named beside it, stands for. Answers whether the
    /// window is to close.
    fn run(&mut self, act: Act) -> bool {
        if let Some(quit) = self.app_run(act) {
            return quit;
        }
        match act {
            Act::NewTab => self.new_tab(),
            Act::NewWindow => new_window(crate::ext::private()),
            Act::NewPrivate => new_window(true),
            Act::OpenFile => self.open_file(),
            // The page does it, as it does when it gets the keys.
            Act::Print => self.tabs[self.active].remote.send(Cmd::Key { name: "p".into(), text: String::new(), mods: crate::interact::CTRL, down: true }),
            Act::CloseTab => return self.close_tab(self.active),
            Act::Quit => return true,
            Act::Cut => self.edit(Edit::Cut),
            Act::Copy => self.edit(Edit::Copy),
            Act::Paste => self.edit(Edit::Paste),
            Act::SelectAll => self.edit(Edit::SelectAll),
            Act::Find => self.find(),
            Act::ZoomIn => self.zoom(1),
            Act::ZoomOut => self.zoom(-1),
            Act::ZoomReset => self.zoom(0),
            Act::Reload => self.reload(),
            Act::Stop => self.stop(),
            Act::Reader => self.read(),
            Act::DevTools => self.toggle_devtools(),
            Act::Back => self.go(-1),
            Act::Forward => self.go(1),
            Act::History => self.open("about:history"),
            Act::ClearHistory => self.forget(),
            Act::Mark => self.mark(),
            Act::Bookmarks => self.open("about:bookmarks"),
            Act::MarksBar | Act::MarkAll | Act::Reopen | Act::Port | Act::Closed | Act::Recent | Act::MarksIn | Act::MarksOther => self.places_run(act),
            Act::Continue => self.session_choose(),
            Act::Extensions => self.open(crate::ext::page::ADDRESS),
            Act::Settings => self.open(crate::settings::page::ADDRESS),
            Act::Help => self.open("about:help"),
            Act::About => self.open("about:swish"),
            Act::OpenLink => {
                if let Some(url) = self.spot.link.take() {
                    self.led_aside(&url);
                    self.tabs.push(Tab::new(&self.wake));
                    self.load_tab(self.tabs.len() - 1, url, true);
                }
            }
            Act::CopyLink => {
                if let Some(url) = self.spot.link.take() {
                    crate::interact::copy(&mut self.clip, url.as_str());
                }
            }
            Act::OpenPicture | Act::OpenFrame | Act::OpenLinkWindow | Act::OpenLinkPrivate | Act::LookUp | Act::SaveLink | Act::SavePicture | Act::SavePage | Act::ReloadFrame | Act::Inspect | Act::Respell(_) | Act::Learn | Act::NoWords => self.aside_run(act),
            Act::CopyPicture => self.tabs[self.active].remote.send(Cmd::CopyPicture),
            Act::CopyPictureAddress => {
                if let Some(url) = self.spot.picture.take() {
                    crate::interact::copy(&mut self.clip, url.as_str());
                }
            }
            Act::Keep | Act::Apps | Act::CopyAddress | Act::InBrowser | Act::RemoveApp => {}
        }
        false
    }

    /// Cut, copy, paste or select all in whatever has the focus: the address, what is looked
    /// for, or else the page (its focused field, or the text picked out of it).
    fn edit(&mut self, what: Edit) {
        if self.editing {
            self.address_edit(what);
        } else if self.finding() {
            self.find_edit(what);
        } else if self.dialog_edit(what) {
        } else {
            self.tabs[self.active].remote.send(Cmd::Edit(what));
        }
        self.redraw();
    }

    /// Ask what to forget, and from how long ago: the page of the history, with its choices of what to clear open.
    fn forget(&mut self) {
        self.new_tab();
        self.load(Url::parse("about:history#clear").unwrap(), true);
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
        if let Some(at) = self.places_at(x, y) {
            return Hit::Place(at);
        }
        if y >= self.chrome() {
            return Hit::Page;
        }
        if self.app.is_some() {
            return self.app_hit(x);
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
            } else if self.on_keep(x) {
                Hit::Keep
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
            w.set_title(&self.title(&title));
        }
    }

    /// Tell a tab's page thread where the window is looking, if that changed.
    fn send_view(&mut self, i: usize) {
        let (vw, vh, scale) = self.view_of(i);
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
        tab.setting_out(tab.load_id);
        // A page that waits for an answer is not to be waited for.
        tab.dialog = None;
        if !push {
            tab.come_back(tab.load_id);
        }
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
                self.tabs[i].doing(stage);
            }
            Note::Loaded { id, url, push } => {
                let tab = &mut self.tabs[i];
                if id != tab.load_id {
                    // Another address was asked for since; unless that comes to nothing, this page is not seen.
                    tab.passed(id, url, push);
                    return;
                }
                tab.loading = None;
                tab.filling = false;
                tab.ended = (self.hover == Hit::Reload).then(std::time::Instant::now);
                tab.settled_in();
                tab.remember();
                // What was being looked for is looked for in the new page.
                tab.found = (0, 0);
                if push {
                    tab.history.truncate(tab.hist_pos + 1);
                    if tab.history.last() != Some(&url) {
                        tab.history.push(url.clone());
                    }
                    tab.hist_pos = tab.history.len() - 1;
                }
                tab.arrived(id, push);
                tab.scroll = 0.0;
                tab.sent.0 = 0.0;
                tab.reader = false;
                tab.offer = None;
                tab.would_listen = None;
                if active {
                    self.asking = None;
                }
                if self.tabs[i].find.as_ref().is_some_and(|b| !b.text.is_empty()) {
                    self.seek_in(i, 0);
                }
                let tab = &mut self.tabs[i];
                if self.live {
                    if push {
                        bar::visited(&mut self.places, i, id, &url);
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
            Note::Rewritten => {
                let tab = &mut self.tabs[i];
                tab.rewritten();
                (tab.scroll, tab.sent.0, tab.found) = (0.0, 0.0, (0, 0));
                (tab.reader, tab.offer, tab.would_listen, tab.filling) = (false, None, None, false);
                tab.title.clear();
                if active {
                    self.asking = None;
                }
                if self.tabs[i].find.as_ref().is_some_and(|b| !b.text.is_empty()) {
                    self.seek_in(i, 0);
                }
            }
            Note::Failed { id } => self.places.failed = Some((i, id)),
            Note::Notice(text) => {
                self.notice = Some((text, std::time::Instant::now()));
                self.redraw();
            }
            Note::Stayed { id } => {
                let tab = &mut self.tabs[i];
                if id == tab.load_id {
                    self.came_to_nothing(i);
                }
            }
            Note::Stopped { id } => {
                if id == self.tabs[i].load_id {
                    self.came_to_nothing(i);
                }
            }
            Note::Filling(on) => self.tabs[i].filling = on,
            Note::Frame(frame) => {
                let tab = &mut self.tabs[i];
                tab.height = frame.height;
                tab.editable = frame.editable;
                tab.prints = frame.prints;
                if tab.loading.is_none() {
                    if self.live && tab.title != frame.title {
                        crate::places::name(&frame.url, &frame.title);
                    }
                    tab.title = frame.title.clone();
                    tab.called(&frame.title);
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
                        w.set_title(&self.title(&title));
                    }
                }
            }
            Note::App(offer) => self.tabs[i].offer = Some(Rc::from(offer)),
            Note::AskApp => self.page_asks(i),
            Note::Dialog(ask) => self.page_says(i, *ask),
            Note::AskMicrophone(url) => {
                self.tabs[i].would_listen = Some(url);
                self.redraw();
            }
            Note::Microphone(on) => {
                self.tabs[i].listening = on;
                self.redraw();
            }
            // No web page leads to where extensions are managed, or to the settings.
            Note::OpenTab(url) | Note::Navigate(url) if crate::ext::page::kept_from(self.tabs[i].url.as_ref(), &url) => {}
            Note::OpenTab(url) if self.app.is_some() => self.in_browser(&url),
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
            Note::Choose(ask, to) => self.page_wants(i, ask, to),
            Note::Folders(from, at, paths, to) => self.page_gets(i, from, at, paths, to),
            Note::Dropped(files) => {
                if active {
                    self.show_dropped(files);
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
            Note::Navigate(url) if self.leaves(&url) => {}
            Note::Navigate(url) => self.load_tab(i, url, true),
            Note::History(d) => self.go_tab(i, d as isize),
            Note::ScrollTo(y, height) => {
                let tab = &mut self.tabs[i];
                tab.height = height;
                tab.scroll = y.clamp(0.0, (tab.height - vh).max(0.0));
                self.send_view(i);
            }
            Note::Entry(what) => self.entry(i, what),
            Note::Typed { id, form } => self.typed_in(i, id, form),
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
            Note::Found { at, of, marks } => {
                self.tabs[i].found = (at, of);
                if let (Some(b), Some(marks)) = (&mut self.tabs[i].find, marks) {
                    b.marks = marks;
                }
                self.redraw();
            }
            Note::Picked(text) => self.find_picked(i, text),
            Note::AskClip(from) => self.page_asks_clip(i, from),
            Note::Spot(spot) => self.spot_told(i, spot),
            // A tab's page is in no frame.
            Note::Up(_) | Note::Floats(_) => {}
            Note::Composed => self.ime_ended(i),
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
                        "Escape" => self.stop(),
                        "Ctrl+s" => drop(self.run(Act::SavePage)),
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
        self.saved();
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
        if let Some(url) = self.tabs[i].walk(delta, self.live) {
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
        self.rouse(i);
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

    /// Answers whether it was the last tab: the window closes with it.
    fn close_tab(&mut self, i: usize) -> bool {
        if self.tabs.len() == 1 {
            return true;
        }
        self.tab_closing(i);
        // Dropping the tab ends its page thread.
        self.tabs.remove(i);
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.show(self.active);
        self.sync_address();
        self.redraw();
        false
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
        self.mark_page();
        self.redraw();
    }

    /// Open one of the browser's own pages in a tab of its own.
    fn open(&mut self, address: &str) {
        if self.app.is_some() {
            return;
        }
        self.new_tab();
        self.load(Url::parse(address).unwrap(), true);
    }

    fn focus_address(&mut self) {
        if self.app.is_some() {
            return;
        }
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
            context::search(&text)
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
        self.caret_drawn();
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

        self.caret = None;
        crate::caret::forget();
        crate::ime::take();
        // Page: the frame its thread last painted. It may be for another scroll offset or size
        // (the thread is catching up, or busy): what overlaps is shown where it now belongs.
        self.send_view(self.active);
        let ps = self.page_scale(self.active);
        let room = self.dev_room(self.active).map(|(w, h)| (w * ps, h * ps));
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
            // While the address is typed the page has no caret.
            self.caret = f.caret.as_ref().and_then(|c| c.moved(first + dy));
            if let Some(c) = self.caret.take() {
                if self.editing {
                    c.show(&mut self.canvas, false);
                } else {
                    self.caret = Some(c);
                }
            }
            let height = tab.height * ps;
            // Around a page shown as in a smaller window there is nothing.
            let (vw, vh) = room.unwrap_or((vw, vh));
            if room.is_some() {
                self.canvas.fill_rect(vw, top, cw as f32, h as f32, FAINT);
                self.canvas.fill_rect(0.0, top + vh, cw as f32, h as f32, FAINT);
            }
            let scrolled = tab.scroll * ps;
            self.find_marks(vw, top, vh);
            if height > vh + 1.0 {
                let th = (vh * vh / height).max(28.0 * s);
                let ty = top + (vh - th) * scrolled / (height - vh);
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

        if self.app.is_some() {
            self.app_bar_draw();
            return self.draw_over(vw, h, top);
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
            } else if self.tabs[i].listening {
                apps::ear(c, x0 + 20.0 * s, cy, s);
            } else {
                rrect(c, x0 + 12.0 * s, cy - 8.0 * s, x0 + 28.0 * s, cy + 8.0 * s, 4.5 * s, badge);
            }
            if let Some(ch) = host.chars().next().filter(|_| spin.is_none() && !self.tabs[i].listening) {
                let letter = ch.to_uppercase().to_string();
                let lw = self.fonts.measure(self.ui_bold, 11.0 * s, &letter);
                c.text(&mut self.fonts, self.ui_bold, 11.0 * s, x0 + 20.0 * s - lw / 2.0, cy + 4.0 * s, &letter, Color::WHITE, 0.0);
            }
            self.dialog_mark(i, x0 + 20.0 * s, cy);
            let c = &mut self.canvas;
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
        let (hover, keep_w) = (self.hover, self.keep_w());
        let stops = self.tabs[self.active].busy();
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
                _ if stops => cross(c, xs[i], cy, 5.0 * s, 1.8 * s, col),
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
            // The line as it is edited: its selection, its caret, and what is offered to finish it.
            App::draw_address(c, &mut self.fonts, self.ui_font, s, (fx0, fy0, fx1, fy1), &self.address, &self.places.line, self.selected, self.hint.as_deref());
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
                let x1 = fx1 - if (tab.zoom - 1.0).abs() > 0.001 { 92.0 } else { 36.0 } * s - keep_w;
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

        self.draw_over(vw, h, top);
    }

    /// What lies over the page, whatever is above it: what is on its way, the find bar and the menu.
    fn draw_over(&mut self, vw: f32, h: u32, top: f32) {
        let s = self.scale;
        let c = &mut self.canvas;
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

        self.find_draw();
        self.session_draw();
        self.dev_draw();
        self.dialog_draw();
        self.places_draw();
        self.apps_draw();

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
        // And the lists of the places, which open over the menu too.
        self.pops_draw();
    }
}

/// The part of the window a page has, as the page sees it: its width and height in CSS pixels,
/// and how many of the window's pixels one of those covers. A page shown larger has fewer CSS
/// pixels to lay itself out in, so its lines are broken anew rather than cut off.
pub(crate) fn page_view(px: (f32, f32), scale: f32, zoom: f32) -> (f32, f32, f32) {
    let s = scale * zoom;
    (px.0 / s, px.1.max(1.0) / s, s)
}

/// What the window does with what the system tells it of the pointer, the keys and itself.
/// Each answers whether the window is to close.
impl App {
    /// Anything but a key.
    fn event(&mut self, event: WindowEvent) -> bool {
        if self.ime_event(&event) || self.session_event(&event) || self.ask_event(&event) || self.dialog_event(&event) {
            return false;
        }
        // The developer tools see what happens first, and keep what is theirs.
        if self.dev_event(&event) {
            return false;
        }
        if self.find_event(&event) {
            return false;
        }
        // Then the bookmarks bar, the lists and the bubble of the places, and the address being edited.
        if self.places_event(&event) {
            return false;
        }
        match event {
            WindowEvent::CloseRequested => return true,
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor as f32;
                self.redraw();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::HoveredFile(_) => self.files_over(true),
            WindowEvent::HoveredFileCancelled => self.files_over(false),
            WindowEvent::DroppedFile(path) => self.dropped.push(path),
            WindowEvent::Focused(true) => self.in_front(true),
            WindowEvent::Focused(false) => {
                self.in_front(false);
                self.alt_alone = false;
                self.aside_over();
                self.close_menu();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.alt_alone = false;
                self.aside_over();
                self.close_menu();
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (-x * 100.0, -y * 100.0),
                    MouseScrollDelta::PixelDelta(p) => (-p.x as f32, -p.y as f32),
                };
                if self.mods.control_key() {
                    self.zoom(if dy < 0.0 { 1 } else { -1 });
                } else if self.hover == Hit::Page {
                    let at = self.on_page();
                    if dx != 0.0 {
                        self.tabs[self.active].remote.send(Cmd::WheelAcross(at.0, at.1, dx));
                    }
                    if dy != 0.0 {
                        self.tabs[self.active].remote.send(Cmd::Wheel(at.0, at.1, dy));
                    }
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
                    self.menu_hover();
                    return false;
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
                self.aside_over();
                if self.menu.is_some() && !(button == MouseButton::Right && self.aside_again()) {
                    return self.menu_press(button).is_some_and(|act| self.run(act));
                }
                let hit = self.hit(self.cursor.0, self.cursor.1);
                match (button, hit) {
                    (MouseButton::Left, Hit::Menu(i)) => self.open_menu(i, false),
                    (MouseButton::Left, Hit::AppMenu) => self.open_app_menu(),
                    (MouseButton::Left, Hit::Keep) => return self.run(Act::Keep),
                    (MouseButton::Left, Hit::Win(2)) => return true,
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
                    (MouseButton::Left, Hit::Zoom) => return self.run(Act::ZoomReset),
                    // The other button opens a menu for the place: the page says what is there first.
                    (MouseButton::Right, Hit::Page) => self.other_down(),
                    (MouseButton::Right, Hit::Address) => {
                        if !self.editing {
                            self.focus_address();
                        }
                        self.spot = Default::default();
                        self.open_at(menu::line_context(), self.cursor, false);
                    }
                    (MouseButton::Left, Hit::Tab(i)) => self.switch_tab(i),
                    (MouseButton::Left, Hit::TabClose(i)) | (MouseButton::Middle, Hit::Tab(i)) | (MouseButton::Middle, Hit::TabClose(i)) => return self.close_tab(i),
                    (MouseButton::Left, Hit::NewTab) => self.new_tab(),
                    // (The buttons of the toolbar go as they come up: held, they open a list. See `bar`.)
                    (MouseButton::Back, _) => self.go(-1),
                    (MouseButton::Forward, _) => self.go(1),
                    (MouseButton::Left, Hit::Reload) if self.tabs[self.active].busy() => self.stop(),
                    (MouseButton::Left, Hit::Reload) if self.tabs[self.active].just_there() => {}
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
                        self.steady();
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
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Right, .. } => self.other_up(),
            _ => {}
        }
        false
    }

    /// A key went down (which types `text`) or came up.
    fn key_event(&mut self, key: &Key, text: Option<&str>, pressed: bool, repeat: bool) -> bool {
        if pressed {
            self.steady();
            if self.ime_key(key) {
                return false;
            }
        }
        if self.ask_key(key, pressed, repeat) || self.dialog_key(key, text, pressed, repeat) || self.session_key(key, pressed) || self.dev_keys(key, text, pressed) {
            return false;
        }
        if let Some(quit) = self.places_keys(key, text, pressed) {
            return quit;
        }
        if self.aside_key(key, pressed, repeat) {
            self.redraw();
            return false;
        }
        if pressed {
            return self.key_down(key, text, repeat);
        }
        if matches!(key, Key::Named(NamedKey::Alt)) {
            self.alt_released();
        } else if !self.editing && self.menu.is_none() {
            self.tabs[self.active].remote.send(Cmd::Key { name: key_name(key), text: String::new(), mods: self.held(), down: false });
        }
        false
    }

    fn key_down(&mut self, key: &Key, text: Option<&str>, repeat: bool) -> bool {
        let ctrl = self.mods.control_key() || self.mods.super_key();
        let alt = self.mods.alt_key();
        let finding = self.finding();
        let shift = self.mods.shift_key();
        let (used, chosen) = self.menu_key(key, repeat);
        let mut quit = chosen.is_some_and(|act| self.run(act));
        if used {
            self.redraw();
            return quit;
        }
        // What the keys do, the menus do too: both go by way of `run`.
        match key {
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("f") => quit |= self.run(Act::Find),
            // In the address or the find bar; in the page, its own handling of the keys does the same.
            Key::Character(c) if ctrl && !alt && !shift && (self.editing || finding) && Edit::of(c).is_some() => {
                if let Some(what) = Edit::of(c) {
                    self.edit(what);
                }
            }
            _ if self.find_key(key, text) => {}
            Key::Named(NamedKey::Enter) if self.editing => self.submit_address(),
            Key::Named(NamedKey::Escape) if self.editing => self.sync_address(),
            Key::Named(NamedKey::Backspace) if self.editing => {
                // The first press only turns down what was offered.
                if self.hint.take().is_some() {
                    self.redraw();
                    return quit;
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
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("n") => quit |= self.run(if shift { Act::NewPrivate } else { Act::NewWindow }),
            Key::Character(c) if ctrl && shift && c.eq_ignore_ascii_case("p") => quit |= self.run(Act::NewPrivate),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("d") => quit |= self.run(Act::Mark),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("h") => quit |= self.run(Act::History),
            Key::Character(c) if ctrl && c == "," => quit |= self.run(Act::Settings),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("j") => self.open("about:downloads"),
            Key::Character(c) if ctrl && shift && c.eq_ignore_ascii_case("o") => quit |= self.run(Act::Bookmarks),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("o") => quit |= self.run(Act::OpenFile),
            Key::Named(NamedKey::Delete) if ctrl && shift => quit |= self.run(Act::ClearHistory),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("t") => quit |= self.run(Act::NewTab),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("w") => quit |= self.run(Act::CloseTab),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("r") => quit |= self.run(Act::Reload),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("q") => quit |= self.run(Act::Quit),
            Key::Character(c) if ctrl && matches!(c.as_str(), "+" | "=") => quit |= self.run(Act::ZoomIn),
            Key::Character(c) if ctrl && matches!(c.as_str(), "-" | "_") => quit |= self.run(Act::ZoomOut),
            Key::Character(c) if ctrl && c == "0" => quit |= self.run(Act::ZoomReset),
            Key::Named(NamedKey::Tab) if ctrl => {
                let n = self.tabs.len();
                self.switch_tab(if self.mods.shift_key() { (self.active + n - 1) % n } else { (self.active + 1) % n });
            }
            Key::Named(NamedKey::F5) => quit |= self.run(Act::Reload),
            // With the keyboard in the page, the page gets it like any other key.
            Key::Character(c) if ctrl && !alt && !shift && self.editing && c.eq_ignore_ascii_case("p") && self.tabs[self.active].prints => quit |= self.run(Act::Print),
            // So does this one, which comes back if the page has no use for it.
            Key::Character(c) if ctrl && !alt && !shift && self.editing && c.eq_ignore_ascii_case("s") => quit |= self.run(Act::SavePage),
            Key::Named(NamedKey::F9) => quit |= self.run(Act::Reader),
            Key::Named(NamedKey::F1) => quit |= self.run(Act::Help),
            Key::Named(NamedKey::ArrowLeft) if alt => quit |= self.run(Act::Back),
            Key::Named(NamedKey::ArrowRight) if alt => quit |= self.run(Act::Forward),
            _ if self.editing => {
                if let Some(t) = text {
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
            // A page that is being fetched or built has no ear for keys.
            Key::Named(NamedKey::Escape) if self.tabs[self.active].loading.is_some() => self.stop(),
            // Keys go to the page first; what it leaves alone comes back for the window to act on.
            k => {
                let text = text.unwrap_or_default().to_string();
                let mods = self.held();
                self.tabs[self.active].remote.send(Cmd::Key { name: key_name(k), text, mods, down: true });
            }
        }
        self.redraw();
        quit
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_decorations(!OWN_FRAME)
            .with_title(self.title(""))
            .with_window_icon(crate::apps::icon().or_else(crate::brand::icon).and_then(|(w, h, rgba)| winit::window::Icon::from_rgba(rgba, w, h).ok()))
            .with_inner_size(LogicalSize::new(self.size.0, self.size.1 + apps::chrome_h(self.app.is_some()) as u32))
            .with_min_inner_size(LogicalSize::new(420, 260));
        // Without a bar of the system's, the window still casts its shadow.
        #[cfg(windows)]
        let attrs = winit::platform::windows::WindowAttributesExtWindows::with_undecorated_shadow(attrs, true);
        let screens: Vec<_> = el.available_monitors().map(|m| (m.position().x, m.position().y, m.size().width, m.size().height)).collect();
        let attrs = self.session_place(&screens, attrs);
        let window = Rc::new(el.create_window(attrs).expect("failed to create window"));
        let context = softbuffer::Context::new(window.clone()).expect("failed to create display context");
        self.surface = Some(softbuffer::Surface::new(&context, window.clone()).expect("failed to create surface"));
        let size = window.inner_size();
        self.scale = window.scale_factor() as f32;
        self.canvas = Canvas::new(size.width.max(1) as usize, size.height.max(1) as usize);
        self.window = Some(window);
        if !self.session_begin() {
            let url = self.initial.clone();
            self.load(url, true);
        }
        self.dev_begin(false);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let quit = match event {
            WindowEvent::KeyboardInput { event, .. } => self.key_event(&event.logical_key, event.text.as_deref(), event.state == ElementState::Pressed, event.repeat),
            event => self.event(event),
        };
        if quit && self.may_close() {
            el.exit();
        }
    }

    /// Between window events: take in what the page threads sent. They wake the window when
    /// they have something; while a page is on its way the progress bar keeps moving.
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.aside.leave {
            return el.exit();
        }
        self.read_notes();
        self.files_chosen();
        self.places_tick();
        self.settings_tick();
        let due = self.session_tick();
        let held = self.files_tick();
        let blink = self.blink();
        let hold = self.hold_tick();
        self.ime_tick();
        if self.tabs.iter().any(|t| t.loading.is_some()) {
            if self.tabs[self.active].loading.is_some() {
                self.redraw();
            }
            el.set_control_flow(ControlFlow::WaitUntil(std::time::Instant::now() + std::time::Duration::from_millis(16)));
        } else if held {
            el.set_control_flow(ControlFlow::WaitUntil(std::time::Instant::now() + std::time::Duration::from_millis(50)));
        } else {
            // Whichever is due first: the window to be written down, or the caret to come or go.
            el.set_control_flow(due.into_iter().chain(blink).chain(hold).min().map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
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
        // A window among others, not a start of the browser.
        cmd.env("SWISH_REOPEN", "none");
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
        spot: Default::default(),
        aside: context::Aside::new(),
        clip: String::new(),
        choosing: false,
        files: std::sync::mpsc::channel(),
        folders: std::sync::mpsc::channel(),
        dragging: false,
        dropped: Vec::new(),
        caret: None,
        caret_from: std::time::Instant::now(),
        caret_on: true,
        ime: ime::Method::new(),
        focused: true,
        places: bar::Places::new(),
        session: session::Session::new(),
        prefs: prefs::Prefs::now(),
        app: crate::apps::open().cloned(),
        asking: None,
        #[cfg(test)]
        launched: Vec::new(),
        #[cfg(test)]
        home: None,
    }
}

pub fn run(url: Url, size: (u32, u32), zoom: f32) {
    crate::apps::WINDOW.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::audio::device::WINDOW.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::clip::open();
    let event_loop = EventLoop::<()>::with_user_event().build().expect("failed to create event loop");
    let proxy = event_loop.create_proxy();
    let wake: Wake = std::sync::Arc::new(move || {
        let _ = proxy.send_event(());
    });
    let mut app = new_app(url, size, wake, true);
    app.hear();
    app.tabs[0].zoom = zoom;
    app.session_prepare(std::env::var("SWISH_REOPEN").ok().as_deref());
    // The places are read meanwhile, on a thread of their own: the window does not wait for them.
    crate::places::warm(app.wake.clone());
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("error: {e}");
    }
    app.places_end();
    crate::downloads::leave();
}

/// Render the window, chrome included, without opening it: one tab per URL, the first one active,
/// its page shown at `zoom` times its size, and with the menu of that name open if one is asked for.
pub fn snapshot(urls: &[Url], size: (u32, u32), scale: f32, zoom: f32, open: Option<&str>) -> Canvas {
    // A window has read its places by the time anyone looks at it.
    crate::places::with(|_| ());
    let mut app = new_app(urls[0].clone(), size, std::sync::Arc::new(|| {}), false);
    app.scale = scale;
    app.tabs[0].zoom = zoom;
    let (w, h) = (size.0, size.1 + (apps::chrome_h(app.app.is_some()) * scale) as u32);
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
        Some((name, None)) if name.starts_with("find:") => {
            app.find();
            app.find_picked(0, name["find:".len()..].to_string());
            // Until the page has not been painted anew for a while.
            while let Ok(note) = app.tabs[0].remote.rx.recv_timeout(std::time::Duration::from_millis(1500)) {
                app.note(0, note);
            }
        }
        Some((name, None)) if app.places_show(name) => {}
        Some((name, None)) if app.aside_show(name) => {}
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, TouchPhase};

    const P: &str = "This is a sentence of the article, which goes on for a while, and then goes on some more so that it says enough to count.";
    const A: &str = "<!DOCTYPE html><title>A</title><body style='margin:0;background:rgb(200,0,0)'>\
        <a href='b.html' style='display:block;height:30px'>to b</a>\
        <button style='display:block;height:30px;width:200px' onclick=\"history.pushState(null,'','a.html?pushed')\">push</button>\
        <input style='display:block;height:30px;width:200px;box-sizing:border-box' oninput=\"document.title='typed '+this.value\" onkeyup=\"document.title='up '+event.key\">\
        <p style='height:30px;margin:0'>word another</p>\
        <button style='display:block;height:30px;width:200px' onclick='window.scrollTo(0,300)'>down</button>\
        <div style='height:3000px'></div><p style='margin:0'>needle</p>";
    const B: &str = "<!DOCTYPE html><title>B</title><body style='margin:0'>\
        <button style='display:block;height:30px;width:200px' onclick='history.back()'>back</button><p>findme one findme two findme</p>";

    /// The folders a test made, taken away again when the test is over.
    struct Made(std::cell::RefCell<Vec<std::path::PathBuf>>);

    impl Drop for Made {
        fn drop(&mut self) {
            for dir in self.0.borrow().iter() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    thread_local! {
        static MADE: Made = const { Made(std::cell::RefCell::new(Vec::new())) };
    }

    /// Pages in a folder of their own; answers the address of the first.
    fn site(name: &str, files: &[(&str, &str)]) -> Url {
        let dir = std::env::temp_dir().join(format!("swish-window-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        MADE.with(|m| m.0.borrow_mut().push(dir.clone()));
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        Url::from_file_path(dir.join(files[0].0)).unwrap()
    }

    fn data(html: &str) -> Url {
        let text: String = url::form_urlencoded::byte_serialize(html.as_bytes()).collect();
        Url::parse(&format!("data:text/html,{}", text.replace('+', "%20"))).unwrap()
    }

    /// Take in what the page threads send until something is so.
    fn until(app: &mut App, what: &str, so: impl Fn(&App) -> bool) {
        let begun = Instant::now();
        loop {
            app.read_notes();
            if so(app) {
                return;
            }
            let t = &app.tabs[app.active];
            assert!(begun.elapsed() < Duration::from_secs(20), "waited in vain for {what}: title {:?}, scroll {}, found {:?}, status {:?}", t.title, t.scroll, t.found, app.status);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Wait for the page on its way in the tab on show, and for the first picture of it.
    fn arrive(app: &mut App) {
        let i = app.active;
        assert!(app.tabs[i].loading.is_some(), "nothing is on its way");
        let mut built = false;
        loop {
            let note = app.tabs[i].remote.rx.recv_timeout(Duration::from_secs(20)).expect("waited in vain for the page");
            let picture = matches!(note, Note::Frame(_));
            app.note(i, note);
            built |= app.tabs[i].loading.is_none();
            if built && picture {
                return;
            }
        }
    }

    /// A window that is not on any screen, 900 wide with 600 of it for the page, showing a page.
    fn window(url: Url) -> App {
        let mut app = new_app(url.clone(), (900, 600), std::sync::Arc::new(|| {}), true);
        app.canvas = Canvas::new(900, 600 + (menu::BAR_H + TABS_H + TOOL_H) as usize);
        app.load(url, true);
        arrive(&mut app);
        app
    }

    /// Move the pointer to a place in the window.
    fn point(app: &mut App, x: f32, y: f32) {
        assert!(!app.event(WindowEvent::CursorMoved { device_id: DeviceId::dummy(), position: PhysicalPosition::new(x as f64, y as f64) }));
    }

    /// Move the pointer to a place on the page.
    fn over(app: &mut App, x: f32, y: f32) {
        let top = app.chrome();
        point(app, x, top + y);
    }

    fn button(app: &mut App, state: ElementState, button: MouseButton) -> bool {
        app.event(WindowEvent::MouseInput { device_id: DeviceId::dummy(), state, button })
    }

    /// Press a button where the pointer is, and let it go. Answers whether the window is to close.
    fn click(app: &mut App, b: MouseButton) -> bool {
        let quit = button(app, ElementState::Pressed, b);
        button(app, ElementState::Released, b) || quit
    }

    fn wheel(app: &mut App, lines: f32) {
        app.event(WindowEvent::MouseWheel { device_id: DeviceId::dummy(), delta: MouseScrollDelta::LineDelta(0.0, lines), phase: TouchPhase::Moved });
    }

    /// The key a name stands for, and what it types.
    fn named(name: &str) -> (Key, Option<String>) {
        let key = match name {
            "Enter" => NamedKey::Enter,
            "Escape" => NamedKey::Escape,
            "Backspace" => NamedKey::Backspace,
            "Delete" => NamedKey::Delete,
            "Tab" => NamedKey::Tab,
            "Space" => NamedKey::Space,
            "Alt" => NamedKey::Alt,
            "ArrowLeft" => NamedKey::ArrowLeft,
            "ArrowRight" => NamedKey::ArrowRight,
            "ArrowUp" => NamedKey::ArrowUp,
            "ArrowDown" => NamedKey::ArrowDown,
            "PageUp" => NamedKey::PageUp,
            "PageDown" => NamedKey::PageDown,
            "Home" => NamedKey::Home,
            "End" => NamedKey::End,
            "F1" => NamedKey::F1,
            "F3" => NamedKey::F3,
            "F5" => NamedKey::F5,
            "F6" => NamedKey::F6,
            "F9" => NamedKey::F9,
            "F10" => NamedKey::F10,
            "Menu" => NamedKey::ContextMenu,
            c => return (Key::Character(c.into()), Some(c.to_string())),
        };
        let text = match key {
            NamedKey::Enter => Some("\r"),
            NamedKey::Space => Some(" "),
            NamedKey::Backspace => Some("\u{8}"),
            NamedKey::Escape => Some("\u{1b}"),
            _ => None,
        };
        (Key::Named(key), text.map(str::to_string))
    }

    /// Press a key and let it go: "a", "Enter", "Ctrl+Shift+o", "Alt+ArrowLeft". Answers whether the window is to close.
    fn key(app: &mut App, spec: &str) -> bool {
        let (held, name) = match spec.rfind('+') {
            Some(i) if i + 1 < spec.len() => (&spec[..i], &spec[i + 1..]),
            Some(i) if i > 0 => (&spec[..i - 1], "+"),
            _ => ("", spec),
        };
        let mut mods = ModifiersState::empty();
        for m in held.split('+').filter(|m| !m.is_empty()) {
            mods |= match m {
                "Ctrl" => ModifiersState::CONTROL,
                "Shift" => ModifiersState::SHIFT,
                "Alt" => ModifiersState::ALT,
                other => panic!("no such key to hold: {other}"),
            };
        }
        app.mods = mods;
        let (key, text) = named(name);
        // With Ctrl or Alt held a key types nothing.
        let text = text.filter(|_| !mods.control_key() && !mods.alt_key());
        let quit = app.key_event(&key, text.as_deref(), true, false);
        let quit = app.key_event(&key, None, false, false) || quit;
        app.mods = ModifiersState::empty();
        quit
    }

    fn typed(app: &mut App, text: &str) {
        for c in text.chars() {
            assert!(!key(app, &c.to_string()));
        }
    }

    /// The colour of a point of the window as last drawn.
    fn seen(app: &mut App, x: f32, y: f32) -> Color {
        let (w, h) = (app.canvas.w, app.canvas.h);
        app.render(w as u32, h as u32);
        let p = app.canvas.px[y as usize * w + x as usize];
        Color { r: (p >> 16) as u8, g: (p >> 8) as u8, b: p as u8, a: 255 }
    }

    fn title(app: &App) -> &str {
        &app.tabs[app.active].title
    }

    #[test]
    fn every_part_of_the_window_knows_the_pointer() {
        let mut app = window(data("<title>One</title>one"));
        let top = menu::BAR_H;
        let places = [
            ((450.0, 300.0), Hit::Page),
            ((100.0, top + 20.0), Hit::Tab(0)),
            // One tab alone has no cross to close it with.
            ((8.0 + 236.0 - 13.0, top + 20.0), Hit::Tab(0)),
            ((8.0 + 236.0 + 20.0, top + 20.0), Hit::NewTab),
            // Where there is no tab the window is held to be moved, if it draws its own frame.
            ((600.0, top + 20.0), if OWN_FRAME { Hit::Drag } else { Hit::None }),
            ((2.0, top + 20.0), if OWN_FRAME { Hit::Drag } else { Hit::None }),
            ((26.0, top + 60.0), Hit::Back),
            ((62.0, top + 60.0), Hit::Forward),
            ((98.0, top + 60.0), Hit::Reload),
            ((400.0, top + 60.0), Hit::Address),
            ((870.0, top + 60.0), Hit::Mark),
            ((895.0, top + 60.0), Hit::None),
            // The window's own buttons are at the end of the row of menus: the last of them closes it.
            ((880.0, 5.0), if OWN_FRAME { Hit::Win(2) } else { Hit::None }),
        ];
        for (at, want) in places {
            assert_eq!(app.hit(at.0, at.1), want, "at {at:?}");
        }
        let file = app.titles()[0];
        assert_eq!(app.hit((file.0 + file.1) / 2.0, 10.0), Hit::Menu(0));
        // The zoom shows in the field only while the page is not its own size.
        assert_eq!(app.hit(825.0, top + 60.0), Hit::Address);
        app.tabs[0].zoom = 1.5;
        assert_eq!(app.hit(825.0, top + 60.0), Hit::Zoom);
        // With two tabs each has a cross; someone typing an address has the whole field for it.
        app.tabs.push(Tab::new(&app.wake));
        assert_eq!(app.hit(8.0 + 236.0 - 13.0, top + 20.0), Hit::TabClose(0));
        assert_eq!(app.hit(8.0 + 236.0 + 100.0, top + 20.0), Hit::Tab(1));
        assert_eq!(app.hit(8.0 + 2.0 * 236.0 + 20.0, top + 20.0), Hit::NewTab);
        app.editing = true;
        assert_eq!((app.hit(870.0, top + 60.0), app.hit(825.0, top + 60.0)), (Hit::Address, Hit::Address));
        // A window on a denser screen has everything that much larger.
        app.scale = 2.0;
        app.editing = false;
        assert_eq!(app.chrome(), 216.0);
        assert_eq!((app.hit(52.0, 2.0 * (top + 60.0)), app.hit(52.0, top + 60.0)), (Hit::Back, Hit::Tab(0)));
        app.tabs.truncate(1);
        assert_eq!(app.viewport(), (300.0, 164.0), "and the page has fewer of its own pixels, the more so for being zoomed");
    }

    #[test]
    fn the_address_field_takes_what_is_typed_and_goes_there() {
        let mut app = window(data("<title>One</title>one"));
        let shown = app.address.clone();
        assert!(shown.starts_with("data:text/html,") && !app.editing);
        // A press in the field selects the address; another lets go of the selection.
        point(&mut app, 400.0, 86.0);
        assert_eq!(app.hover, Hit::Address);
        button(&mut app, ElementState::Pressed, MouseButton::Left);
        assert!(app.editing && app.selected);
        button(&mut app, ElementState::Pressed, MouseButton::Left);
        assert!(app.editing && !app.selected);
        assert_eq!(seen(&mut app, 400.0, 70.0), EMBER, "the field someone types in has a ring round it");
        key(&mut app, "Escape");
        assert!(!app.editing && app.address == shown);
        assert_eq!(seen(&mut app, 400.0, 70.0), PAPER);
        // What is typed takes the place of a selected address; the arrows keep it and let go.
        key(&mut app, "Ctrl+l");
        assert!(app.editing && app.selected);
        typed(&mut app, "ab");
        assert_eq!((app.address.as_str(), app.selected), ("ab", false));
        key(&mut app, "Backspace");
        assert_eq!(app.address, "a");
        key(&mut app, "Ctrl+a");
        assert!(app.selected);
        key(&mut app, "ArrowRight");
        typed(&mut app, "b");
        assert_eq!(app.address, "ab");
        key(&mut app, "Ctrl+a");
        key(&mut app, "Backspace");
        assert_eq!((app.address.as_str(), app.selected), ("", false));
        // Cut and paste work on it.
        typed(&mut app, "xy");
        key(&mut app, "Ctrl+a");
        key(&mut app, "Ctrl+x");
        assert_eq!(app.address, "");
        key(&mut app, "Ctrl+v");
        key(&mut app, "Ctrl+v");
        assert_eq!(app.address, "xyxy");
        key(&mut app, "Ctrl+a");
        key(&mut app, "Ctrl+c");
        key(&mut app, "Ctrl+v");
        assert_eq!(app.address, "xyxy", "what is pasted takes the place of what is selected");
        // Enter with nothing typed goes nowhere.
        key(&mut app, "Ctrl+a");
        key(&mut app, "Backspace");
        key(&mut app, "Enter");
        assert!(app.editing && app.tabs[0].loading.is_none());
        // One of the browser's own pages.
        typed(&mut app, " about:swish");
        key(&mut app, "Enter");
        assert!(!app.editing);
        assert_eq!(app.tabs[0].loading.as_ref().unwrap().url.as_str(), "about:swish");
        arrive(&mut app);
        assert_eq!((title(&app), app.address.as_str()), ("About Swish", "about:swish"));
        assert_eq!(app.tabs[0].history.iter().map(Url::as_str).collect::<Vec<_>>(), [shown.as_str(), "about:swish"]);
        assert!(app.state().back && !app.state().forward);
        // The name of a file that is there is the file.
        key(&mut app, "Ctrl+l");
        typed(&mut app, "Cargo.toml");
        key(&mut app, "Enter");
        let going = app.tabs[0].loading.as_ref().unwrap().url.clone();
        assert!(going.scheme() == "file" && going.path().ends_with("/Cargo.toml"), "{going}");
        // Someone typing the next address while a page is on its way keeps what they typed.
        key(&mut app, "Ctrl+l");
        typed(&mut app, "next");
        until(&mut app, "the file", |a| a.tabs[0].loading.is_none());
        assert_eq!((app.address.as_str(), app.editing), ("next", true));
        assert_eq!(app.tabs[0].url.as_ref(), Some(&going));
        key(&mut app, "Escape");
        assert_eq!(app.address, going.as_str());

        // A place gone to before is offered to finish what is typed; Backspace turns it down first.
        crate::places::visit(&Url::parse("https://example.org/docs").unwrap());
        key(&mut app, "Ctrl+l");
        typed(&mut app, "exa");
        assert_eq!(app.hint.as_deref(), Some("mple.org"));
        assert_eq!(seen(&mut app, 400.0, 70.0), EMBER);
        key(&mut app, "Backspace");
        assert_eq!((app.address.as_str(), app.hint.as_deref()), ("exa", None));
        key(&mut app, "Backspace");
        assert_eq!(app.address, "ex");
        typed(&mut app, "q");
        assert_eq!(app.hint, None, "nothing gone to begins so");
        // The other button in the field opens the menu for a line of text.
        key(&mut app, "Escape");
        point(&mut app, 400.0, 86.0);
        button(&mut app, ElementState::Pressed, MouseButton::Right);
        assert!(app.editing && app.selected);
        let m = app.menu.as_ref().unwrap();
        assert_eq!((m.bar, m.page, m.rows.clone()), (None, false, menu::line_context()));
        assert!(app.state().copy && app.state().paste);
        assert_eq!(seen(&mut app, 410.0, 96.0), Color::WHITE, "the menu is over the field");
        // Copy, by the keyboard, then Paste by the pointer.
        key(&mut app, "ArrowDown");
        key(&mut app, "ArrowDown");
        key(&mut app, "Enter");
        assert!(app.menu.is_none());
        assert_eq!(app.clip, going.as_str());
        button(&mut app, ElementState::Pressed, MouseButton::Right);
        let p = app.panel().unwrap();
        let row = p.rows[2];
        point(&mut app, (p.x0 + p.x1) / 2.0, (row.0 + row.1) / 2.0);
        assert_eq!(app.menu.as_ref().unwrap().at, Some(2));
        button(&mut app, ElementState::Pressed, MouseButton::Left);
        assert!(app.menu.is_none());
        assert_eq!(app.address, going.as_str(), "pasted over the selected address");
        assert!(!app.selected);
    }

    #[test]
    fn tabs_open_close_and_take_turns() {
        let first = site("tabs", &[("a.html", A), ("b.html", B)]);
        let mut app = window(first.clone());
        let y = menu::BAR_H + 20.0;
        // Ctrl+T: a new tab on show, with the address field ready and empty.
        assert!(!key(&mut app, "Ctrl+t"));
        assert_eq!((app.tabs.len(), app.active), (2, 1));
        assert!(app.editing && app.address.is_empty());
        arrive(&mut app);
        assert_eq!(title(&app), "New Tab");
        assert_eq!(app.address, "", "the start page has no address to show");
        assert!(!app.state().page);
        // Ctrl+Tab goes round the tabs, and with Shift the other way.
        key(&mut app, "Ctrl+Tab");
        assert_eq!((app.active, app.address.as_str(), app.editing), (0, first.as_str(), false));
        key(&mut app, "Ctrl+Tab");
        assert_eq!(app.active, 1);
        key(&mut app, "Ctrl+Shift+Tab");
        key(&mut app, "Ctrl+Shift+Tab");
        assert_eq!(app.active, 1);
        // A press on a tab shows it; the tab on show has the ember cap.
        point(&mut app, 100.0, y);
        assert_eq!(app.hover, Hit::Tab(0));
        assert_eq!(seen(&mut app, 8.0 + 236.0 + 118.0, menu::BAR_H + 7.0), EMBER);
        assert_ne!(seen(&mut app, 8.0 + 118.0, menu::BAR_H + 7.0), EMBER);
        click(&mut app, MouseButton::Left);
        assert_eq!(app.active, 0);
        assert_eq!(seen(&mut app, 8.0 + 118.0, menu::BAR_H + 7.0), EMBER);
        assert_eq!(seen(&mut app, 450.0, 400.0), Color::rgb(200, 0, 0), "the page of the tab on show is what shows");
        // The plus after the last tab opens another.
        point(&mut app, 8.0 + 2.0 * 236.0 + 20.0, y);
        assert_eq!(app.hover, Hit::NewTab);
        click(&mut app, MouseButton::Left);
        assert_eq!((app.tabs.len(), app.active), (3, 2));
        arrive(&mut app);
        // The cross of a tab closes it: the one before the tab on show, so that tab stays on show.
        point(&mut app, 8.0 + 2.0 * 236.0 - 13.0, y);
        assert_eq!(app.hover, Hit::TabClose(1));
        assert!(!click(&mut app, MouseButton::Left));
        assert_eq!((app.tabs.len(), app.active), (2, 1));
        assert_eq!(title(&app), "New Tab");
        // The middle button closes a tab wherever it is pressed on it.
        point(&mut app, 100.0, y);
        assert!(!click(&mut app, MouseButton::Middle));
        assert_eq!((app.tabs.len(), app.active), (1, 0));
        assert_eq!(app.tabs[0].url, None::<Url>.or(Url::parse("about:blank").ok()));
        // A link opened aside, with Ctrl or the middle button, loads in a tab behind this one.
        app.load(first.clone(), true);
        arrive(&mut app);
        over(&mut app, 50.0, 15.0);
        app.mods = ModifiersState::CONTROL;
        click(&mut app, MouseButton::Left);
        app.mods = ModifiersState::empty();
        until(&mut app, "the tab for the link", |a| a.tabs.len() == 2 && a.tabs[1].title == "B");
        click(&mut app, MouseButton::Middle);
        until(&mut app, "another tab for the link", |a| a.tabs.len() == 3 && a.tabs[2].title == "B");
        assert_eq!((app.active, title(&app)), (0, "A"));
        assert!(app.tabs[1].url.as_ref().unwrap().path().ends_with("/b.html"));
        // Ctrl+W closes the tab on show; the last tab takes the window with it.
        assert!(!key(&mut app, "Ctrl+w"));
        assert_eq!((app.tabs.len(), app.active, title(&app)), (2, 0, "B"));
        app.switch_tab(1);
        app.switch_tab(7);
        assert!(!key(&mut app, "Ctrl+w"));
        assert_eq!((app.tabs.len(), app.active), (1, 0));
        assert!(key(&mut app, "Ctrl+w"));
        assert!(key(&mut app, "Ctrl+q"));
        assert!(app.event(WindowEvent::CloseRequested));
        assert!(!app.event(WindowEvent::Resized(winit::dpi::PhysicalSize::new(900, 708))));
        assert!(!app.event(WindowEvent::RedrawRequested));
    }

    #[test]
    fn pages_are_gone_to_and_come_back_to() {
        let first = site("history", &[("a.html", A), ("b.html", B)]);
        let second = first.join("b.html").unwrap();
        let mut app = window(first.clone());
        assert!(!app.state().back && !app.state().forward && app.state().page);
        // The pointer over a link says where it goes.
        over(&mut app, 50.0, 15.0);
        assert_eq!(app.hover, Hit::Page);
        until(&mut app, "the link under the pointer", |a| a.status.is_some());
        assert_eq!(app.status.as_deref(), Some(second.as_str()));
        assert_eq!(seen(&mut app, 4.0, 704.0), INK, "and the window says so at its foot");
        // Off the link there is nothing to say; nor once the pointer has left the window.
        over(&mut app, 50.0, 200.0);
        until(&mut app, "the pointer to be off the link", |a| a.status.is_none());
        over(&mut app, 50.0, 15.0);
        until(&mut app, "the link under the pointer", |a| a.status.is_some());
        app.event(WindowEvent::CursorLeft { device_id: DeviceId::dummy() });
        assert_eq!((app.hover, app.status.clone()), (Hit::None, None));
        // A press on the link goes there.
        over(&mut app, 50.0, 15.0);
        click(&mut app, MouseButton::Left);
        until(&mut app, "the page the link goes to", |a| title(a) == "B");
        assert_eq!(app.address, second.as_str());
        assert_eq!(app.tabs[0].history, [first.clone(), second.clone()]);
        assert!(app.state().back && !app.state().forward);
        assert!(crate::places::with(|s| s.recent(9).iter().any(|p| p.0.ends_with("b.html"))), "where the user has been is remembered");
        // Back with the button of the toolbar, forward with the keys.
        point(&mut app, 26.0, 86.0);
        assert_eq!(app.hover, Hit::Back);
        click(&mut app, MouseButton::Left);
        arrive(&mut app);
        assert_eq!((title(&app), app.tabs[0].hist_pos, app.tabs[0].history.len()), ("A", 0, 2));
        assert!(!app.state().back && app.state().forward);
        key(&mut app, "Alt+ArrowLeft");
        assert!(app.tabs[0].loading.is_none(), "there is nowhere further back");
        key(&mut app, "Alt+ArrowRight");
        arrive(&mut app);
        assert_eq!(title(&app), "B");
        // The page itself may ask to go back.
        over(&mut app, 50.0, 15.0);
        click(&mut app, MouseButton::Left);
        until(&mut app, "the page gone back to", |a| title(a) == "A" && a.tabs[0].loading.is_none());
        assert_eq!(app.tabs[0].hist_pos, 0);
        // The buttons some mice have at the side.
        click(&mut app, MouseButton::Forward);
        arrive(&mut app);
        assert_eq!(title(&app), "B");
        click(&mut app, MouseButton::Back);
        arrive(&mut app);
        point(&mut app, 62.0, 86.0);
        click(&mut app, MouseButton::Left);
        arrive(&mut app);
        assert_eq!(title(&app), "B");
        app.go(-1);
        arrive(&mut app);
        // A script gives the same document a new address: one more place to come back to.
        over(&mut app, 50.0, 45.0);
        click(&mut app, MouseButton::Left);
        until(&mut app, "the new address", |a| a.tabs[0].history.len() == 2 && a.tabs[0].hist_pos == 1);
        assert_eq!(app.address, format!("{first}?pushed"));
        assert_eq!(app.tabs[0].history[0], first, "going on from here forgets what was ahead");
        // Reload asks for the page again: what the file says now is what shows.
        let path = first.to_file_path().unwrap();
        std::fs::write(&path, A.replace("<title>A", "<title>Again")).unwrap();
        key(&mut app, "F5");
        assert_eq!(app.tabs[0].loading.as_ref().unwrap().url.as_str(), format!("{first}?pushed"));
        arrive(&mut app);
        assert_eq!((title(&app), app.tabs[0].history.len()), ("Again", 2));
        std::fs::write(&path, A.replace("<title>A", "<title>Thrice")).unwrap();
        point(&mut app, 98.0, 86.0);
        click(&mut app, MouseButton::Left);
        arrive(&mut app);
        assert_eq!(title(&app), "Thrice");
        std::fs::write(&path, A).unwrap();
        key(&mut app, "Ctrl+r");
        arrive(&mut app);
        assert_eq!(title(&app), "A");
        // What a page thread says of a load that another has overtaken is not taken for the latest.
        let stale = app.tabs[0].load_id;
        app.load(second.clone(), true);
        app.note(0, Note::Loaded { id: stale, url: first.clone(), push: true });
        assert!(app.tabs[0].loading.is_some());
        app.note(0, Note::Stage("Fetching"));
        assert_eq!(app.tabs[0].loading.as_ref().unwrap().stage, "Fetching");
        assert_eq!(seen(&mut app, 4.0, 704.0), INK, "what is waited for shows at the foot of the window");
        arrive(&mut app);
        assert_eq!(title(&app), "B");
        // History, bookmarks and help are pages of the browser's own, each in a new tab.
        for (keys, address) in [("Ctrl+h", "about:history"), ("Ctrl+Shift+o", "about:bookmarks"), ("F1", "about:help")] {
            key(&mut app, keys);
            assert_eq!(app.tabs[app.active].loading.as_ref().unwrap().url.as_str(), address);
            arrive(&mut app);
            assert_eq!(app.address, address);
        }
        assert_eq!((app.tabs.len(), app.active), (4, 3));
        // Clearing asks first what to forget, and from how long ago: the page of the history opens with its choices.
        app.switch_tab(1);
        key(&mut app, "Ctrl+Shift+Delete");
        arrive(&mut app);
        assert_eq!((app.address.as_str(), app.tabs.len(), app.active), ("about:history#clear", 5, 4));
        assert!(!crate::places::with(|s| s.recent(9).is_empty()), "nothing is forgotten before the user says what");
        // The menu leads to the extensions; a web page does not, neither in its own tab nor in a new one.
        let to = Url::parse("about:extensions").unwrap();
        app.note(0, Note::Navigate(to.clone()));
        app.note(0, Note::OpenTab(to.clone()));
        assert!(app.tabs.len() == 5 && app.tabs[0].loading.is_none());
        app.run(Act::Extensions);
        arrive(&mut app);
        assert_eq!((app.address.as_str(), title(&app), app.tabs.len()), ("about:extensions", "Extensions", 6));
    }

    #[test]
    fn text_is_looked_for_in_the_page() {
        let first = site("find", &[("a.html", A), ("b.html", B)]);
        let mut app = window(first.join("b.html").unwrap());
        key(&mut app, "Ctrl+f");
        assert_eq!(app.tabs[0].find.as_ref().map(|b| b.text.as_str()), Some(""));
        assert_eq!(seen(&mut app, 870.0, 120.0), Color::WHITE, "the bar for it is at the top of the page");
        typed(&mut app, "findme");
        until(&mut app, "what was typed to be found", |a| a.tabs[0].found == (1, 3));
        // Enter and F3 go on, Ctrl+G too; with Shift they go back; from the last it is on to the first.
        for (keys, at) in [("Enter", 2), ("F3", 3), ("Shift+Enter", 2), ("Ctrl+g", 3), ("Enter", 1), ("Shift+F3", 3)] {
            key(&mut app, keys);
            until(&mut app, keys, |a| a.tabs[0].found == (at, 3));
        }
        key(&mut app, "Backspace");
        assert_eq!(app.tabs[0].find.as_ref().map(|b| b.text.as_str()), Some("findm"));
        typed(&mut app, "x");
        until(&mut app, "nothing to be found", |a| a.tabs[0].found == (0, 0));
        // Copy and paste work on what is looked for.
        key(&mut app, "Ctrl+a");
        key(&mut app, "Backspace");
        for _ in 0..5 {
            key(&mut app, "Backspace");
        }
        typed(&mut app, "two");
        key(&mut app, "Ctrl+a");
        key(&mut app, "Ctrl+c");
        assert!(app.state().copy && app.state().paste);
        key(&mut app, "End");
        assert!(!app.state().copy, "only what is selected can be copied");
        key(&mut app, "Ctrl+v");
        assert_eq!((app.tabs[0].find.as_ref().map(|b| b.text.as_str()), app.clip.as_str()), (Some("twotwo"), "two"));
        key(&mut app, "Ctrl+a");
        key(&mut app, "Ctrl+x");
        assert_eq!(app.tabs[0].find.as_ref().map(|b| b.text.as_str()), Some(""));
        assert!(!app.state().copy);
        // It is looked for in the next page gone to as well; far down a page, the page moves to show it.
        typed(&mut app, "needle");
        until(&mut app, "nothing to be found", |a| a.tabs[0].found == (0, 0));
        app.load(first.clone(), true);
        until(&mut app, "the needle", |a| a.tabs[0].found == (1, 1));
        until(&mut app, "the page to move to it", |a| a.tabs[0].scroll > 2000.0);
        // Typing the address leaves the bar be; Esc in the bar closes it.
        key(&mut app, "Ctrl+l");
        typed(&mut app, "z");
        assert_eq!((app.address.as_str(), app.tabs[0].find.as_ref().map(|b| b.text.as_str())), ("z", Some("needle")));
        key(&mut app, "Ctrl+f");
        assert!(!app.editing);
        key(&mut app, "Escape");
        assert!(app.tabs[0].find.is_none());
    }

    #[test]
    fn a_page_may_scroll_as_it_loads() {
        // Before its first frame, when the window does not know yet how tall it is.
        let first = site("scrolls", &[("a.html", "<!DOCTYPE html><title>A</title><body style='margin:0'><div style='height:3000px'></div><script>scrollTo(0,700)</script>")]);
        let mut app = window(first);
        until(&mut app, "the page to be painted where it went", |a| a.tabs[0].scroll == 700.0 && a.tabs[0].frame.as_ref().is_some_and(|f| f.scroll == 700.0));
    }

    #[test]
    fn pages_scroll_and_zoom() {
        let first = site("scroll", &[("a.html", A)]);
        let mut app = window(first);
        let whole = 30.0 * 5.0 + 3000.0;
        until(&mut app, "the height of the page", |a| a.tabs[0].height > whole);
        let most = app.tabs[0].height - 600.0;
        assert_eq!(app.max_scroll(), most);
        assert_eq!(seen(&mut app, 893.0, 128.0), Color::rgb(60, 62, 72), "a page longer than the window has a thumb at its side");
        // The wheel over the page is the page's first; what it has no use for moves the page.
        over(&mut app, 450.0, 300.0);
        wheel(&mut app, -1.0);
        until(&mut app, "the wheel", |a| a.tabs[0].scroll == 100.0);
        // Over the window's own parts it moves the page at once.
        point(&mut app, 450.0, 50.0);
        wheel(&mut app, -1.0);
        assert_eq!(app.tabs[0].scroll, 200.0);
        app.event(WindowEvent::MouseWheel { device_id: DeviceId::dummy(), delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 150.0)), phase: TouchPhase::Moved });
        assert_eq!(app.tabs[0].scroll, 50.0);
        wheel(&mut app, 5.0);
        assert_eq!(app.tabs[0].scroll, 0.0);
        // The keys the page leaves alone move it too.
        for (keys, to) in [("ArrowDown", 40.0), ("PageDown", 580.0), ("Space", 1120.0), ("PageUp", 580.0), ("ArrowUp", 540.0), ("End", most), ("Home", 0.0)] {
            key(&mut app, keys);
            until(&mut app, keys, |a| a.tabs[0].scroll == to);
        }
        until(&mut app, "the page to be painted where it is", |a| a.tabs[0].frame.as_ref().is_some_and(|f| f.scroll == 0.0));
        // A script may move it.
        over(&mut app, 50.0, 135.0);
        click(&mut app, MouseButton::Left);
        until(&mut app, "the script to scroll", |a| a.tabs[0].scroll == 300.0);

        // Zoom: the page has fewer of its own pixels to lay itself out in, and is painted larger.
        key(&mut app, "Ctrl+=");
        assert_eq!(app.tabs[0].zoom, 1.1);
        assert!((app.viewport().0 - 900.0 / 1.1).abs() < 0.01);
        until(&mut app, "the page to be painted larger", |a| a.tabs[0].frame.as_ref().is_some_and(|f| (f.scale - 1.1).abs() < 0.001 && f.w == 900));
        assert_eq!(app.state().zoom, 1.1);
        key(&mut app, "Ctrl++");
        assert_eq!(app.tabs[0].zoom, 1.25);
        key(&mut app, "Ctrl+-");
        key(&mut app, "Ctrl+-");
        key(&mut app, "Ctrl+_");
        assert_eq!(app.tabs[0].zoom, 0.9);
        key(&mut app, "Ctrl+0");
        assert_eq!(app.tabs[0].zoom, 1.0);
        // Ctrl and the wheel.
        app.mods = ModifiersState::CONTROL;
        wheel(&mut app, 1.0);
        wheel(&mut app, 1.0);
        assert_eq!(app.tabs[0].zoom, 1.25);
        wheel(&mut app, -1.0);
        app.mods = ModifiersState::empty();
        assert_eq!(app.tabs[0].zoom, 1.1);
        // How much shows in the field while it is not the page's own size; a press there undoes it.
        assert_eq!(seen(&mut app, 825.0, 78.0), EMBER_TINT);
        point(&mut app, 825.0, 86.0);
        assert_eq!(app.hover, Hit::Zoom);
        assert_eq!(seen(&mut app, 825.0, 78.0), EMBER);
        click(&mut app, MouseButton::Left);
        assert_eq!(app.tabs[0].zoom, 1.0);
        assert_eq!(seen(&mut app, 825.0, 78.0), FIELD);
        // The point of the document under the pointer allows for both zoom and scroll.
        app.tabs[0].zoom = 2.0;
        app.tabs[0].scroll = 300.0;
        over(&mut app, 100.0, 50.0);
        assert_eq!(app.on_page(), (50.0, 325.0));
    }

    #[test]
    fn the_page_gets_the_keys_and_the_pointer() {
        let first = site("input", &[("a.html", A), ("b.html", B)]);
        let mut app = window(first.clone());
        // A press in a field of the page, and what is typed goes there.
        over(&mut app, 50.0, 75.0);
        click(&mut app, MouseButton::Left);
        typed(&mut app, "hi");
        until(&mut app, "the page to hear the keys", |a| title(a) == "up i");
        assert!(app.tabs[0].editable.field && app.state().paste && !app.state().copy);
        key(&mut app, "Ctrl+a");
        until(&mut app, "the text of the field to be selected", |a| a.tabs[0].editable.picked);
        assert!(app.state().copy && app.state().cut);
        // The Edit menu's entries go to the page when that is where the keys go.
        assert!(!app.run(Act::Cut));
        until(&mut app, "the field to be cut from", |a| title(a) == "typed");
        assert!(!app.run(Act::Paste));
        assert!(!app.run(Act::Paste));
        until(&mut app, "the field to be pasted into", |a| title(a) == "typed hihi");
        // Two presses close together pick a word out of the page.
        over(&mut app, 20.0, 105.0);
        click(&mut app, MouseButton::Left);
        click(&mut app, MouseButton::Left);
        assert_eq!(app.last_press.map(|p| p.2), Some(2));
        until(&mut app, "the word to be picked", |a| a.tabs[0].editable.picked && !a.tabs[0].editable.field);
        assert!(app.state().copy && !app.state().cut && !app.state().paste);
        assert!(!app.run(Act::Copy));
        // The other button asks the page what is at the place, and the menu for it opens there.
        over(&mut app, 50.0, 15.0);
        click(&mut app, MouseButton::Right);
        until(&mut app, "the menu for the link", |a| a.menu.is_some());
        let second = first.join("b.html").unwrap();
        assert_eq!(app.spot.link.as_ref(), Some(&second));
        let m = app.menu.as_ref().unwrap();
        assert_eq!((m.bar, m.page, m.corner), (None, true, app.cursor));
        assert_eq!(m.rows[..6], [Some(Act::OpenLink), Some(Act::OpenLinkWindow), Some(Act::OpenLinkPrivate), None, Some(Act::SaveLink), Some(Act::CopyLink)]);
        // Copy link, with the keys.
        for _ in 0..5 {
            key(&mut app, "ArrowDown");
        }
        assert!(!key(&mut app, "Enter"));
        assert_eq!((app.clip.as_str(), app.menu.is_none()), (second.as_str(), true));
        // Open link in a new tab, with the pointer.
        click(&mut app, MouseButton::Right);
        until(&mut app, "the menu for the link", |a| a.menu.is_some());
        let p = app.panel().unwrap();
        point(&mut app, (p.x0 + p.x1) / 2.0, (p.rows[0].0 + p.rows[0].1) / 2.0);
        button(&mut app, ElementState::Pressed, MouseButton::Left);
        until(&mut app, "the tab for the link", |a| a.tabs.len() == 2 && a.tabs[1].title == "B");
        assert_eq!(app.active, 0);
        // A menu closes when the wheel turns or the window is no longer the one in front.
        click(&mut app, MouseButton::Right);
        until(&mut app, "the menu", |a| a.menu.is_some());
        wheel(&mut app, -1.0);
        assert!(app.menu.is_none());
        point(&mut app, 400.0, 86.0);
        click(&mut app, MouseButton::Right);
        assert!(app.menu.is_some());
        app.event(WindowEvent::Focused(false));
        assert!(app.menu.is_none());
        app.event(WindowEvent::ModifiersChanged(ModifiersState::SHIFT.into()));
        assert_eq!(app.held(), crate::interact::SHIFT);
        app.mods = ModifiersState::CONTROL | ModifiersState::ALT;
        assert_eq!(app.held(), crate::interact::CTRL | crate::interact::ALT);
    }

    #[test]
    fn the_menus_of_the_bar_do_what_the_keys_do() {
        let first = site("menus", &[("a.html", A), ("b.html", B)]);
        let mut app = window(first.clone());
        // View, by the pointer: Zoom in.
        let view = menu::BAR.iter().position(|m| m.title == "View").unwrap();
        let t = app.titles()[view];
        point(&mut app, (t.0 + t.1) / 2.0, 12.0);
        assert_eq!(app.hover, Hit::Menu(view));
        button(&mut app, ElementState::Pressed, MouseButton::Left);
        assert_eq!(app.menu.as_ref().map(|m| m.bar), Some(Some(view)));
        let p = app.panel().unwrap();
        let i = app.menu.as_ref().unwrap().rows.iter().position(|r| *r == Some(Act::ZoomIn)).unwrap();
        point(&mut app, (p.x0 + p.x1) / 2.0, (p.rows[i].0 + p.rows[i].1) / 2.0);
        assert_eq!(seen(&mut app, p.x0 + 8.0, (p.rows[i].0 + p.rows[i].1) / 2.0), EMBER_TINT, "the entry under the pointer is in hand");
        assert!(!button(&mut app, ElementState::Pressed, MouseButton::Left));
        assert_eq!((app.tabs[0].zoom, app.menu.is_none()), (1.1, true));
        // The same menu by the keys: Alt+V, then the letter of the one entry that begins so.
        key(&mut app, "Alt+v");
        assert_eq!(app.menu.as_ref().map(|m| m.bar), Some(Some(view)));
        key(&mut app, "a");
        assert_eq!((app.tabs[0].zoom, app.menu.is_none()), (1.0, true), "Actual size");
        // Alt alone opens the first menu; its last entry closes the window.
        app.key_event(&Key::Named(NamedKey::Alt), None, true, false);
        app.key_event(&Key::Named(NamedKey::Alt), None, false, false);
        assert_eq!(app.menu.as_ref().map(|m| m.bar), Some(Some(0)));
        key(&mut app, "ArrowUp");
        assert!(key(&mut app, "Enter"), "Quit");
        // Every entry that the window answers by itself.
        assert!(!app.run(Act::Find));
        assert_eq!(app.tabs[0].find.as_ref().map(|b| b.text.as_str()), Some(""));
        app.tabs[0].find = None;
        assert!(!app.run(Act::NewTab));
        arrive(&mut app);
        assert!(!app.run(Act::About));
        arrive(&mut app);
        assert_eq!((app.tabs.len(), title(&app)), (3, "About Swish"));
        assert!(!app.run(Act::CloseTab));
        assert!(!app.run(Act::CloseTab));
        assert_eq!((app.tabs.len(), app.active), (1, 0));
        app.address = "typed".into();
        app.editing = true;
        assert!(!app.run(Act::SelectAll));
        assert!(app.selected);
        assert!(!app.run(Act::Find), "looking for something ends the typing of an address");
        assert_eq!((app.editing, app.address.as_str()), (false, first.as_str()));
        app.tabs[0].find = None;
    }

    #[test]
    fn pages_are_marked_and_read() {
        let article = format!("<!DOCTYPE html><title>Piece</title><body style='margin:0'><nav>Somewhere else</nav><article><p>{P}</p><p>{P}</p><p>{P}</p></article>");
        let first = site("read", &[("article.html", &article), ("b.html", B)]);
        let mut app = window(first.clone());
        // Ctrl+D marks the page as one to come back to; the ribbon in the field shows it, and a bubble opens to name the bookmark.
        assert!(!app.state().marked);
        key(&mut app, "Ctrl+d");
        assert!(app.tabs[0].marked && app.state().marked && crate::places::marked(&first));
        assert_eq!(seen(&mut app, 886.0 - 22.0, 86.0), EMBER);
        assert!(app.places.bubble.is_some());
        key(&mut app, "Enter");
        assert!(app.places.bubble.is_none() && app.tabs[0].marked);
        // A press on the ribbon opens the bubble again; Remove, there, takes the mark off.
        point(&mut app, 870.0, 86.0);
        assert_eq!(app.hover, Hit::Mark);
        click(&mut app, MouseButton::Left);
        assert!(app.places.bubble.is_some() && app.tabs[0].marked);
        key(&mut app, "Tab");
        key(&mut app, "Tab");
        key(&mut app, "Tab");
        key(&mut app, "Enter");
        assert!(app.places.bubble.is_none() && !app.tabs[0].marked && !crate::places::marked(&first));
        assert_ne!(seen(&mut app, 886.0 - 22.0, 86.0), EMBER);
        key(&mut app, "Ctrl+d");
        key(&mut app, "Escape");
        assert!(app.places.bubble.is_none() && app.tabs[0].marked, "Escape leaves the bookmark as it was made");
        // A marked page is known for one when it is come back to.
        app.load(first.join("b.html").unwrap(), true);
        arrive(&mut app);
        assert!(!app.tabs[0].marked);
        app.go(-1);
        arrive(&mut app);
        assert!(app.tabs[0].marked);
        // F9 shows the article by itself, under the same address, and again shows the whole page.
        let text = |a: &App| a.tabs[0].frame.as_ref().map(|f| f.title.clone());
        key(&mut app, "F9");
        until(&mut app, "the article by itself", |a| a.tabs[0].reader && a.tabs[0].loading.is_none());
        assert!(app.state().reader);
        assert_eq!((app.address.as_str(), app.tabs[0].history.len()), (first.as_str(), 2));
        until(&mut app, "the article to be painted", |a| text(a).as_deref() == Some("Piece"));
        seen(&mut app, 0.0, 0.0);
        key(&mut app, "F9");
        arrive(&mut app);
        assert!(!app.tabs[0].reader && !app.state().reader);
        // A page with no article says so.
        app.go(1);
        arrive(&mut app);
        key(&mut app, "F9");
        until(&mut app, "word that there is no article", |a| a.status.is_some());
        assert_eq!(app.status.as_deref(), Some("There is no article on this page to show by itself"));
        assert!(!app.tabs[0].reader);
        // The start page is not a place to mark.
        key(&mut app, "Ctrl+t");
        arrive(&mut app);
        key(&mut app, "Escape");
        key(&mut app, "Ctrl+d");
        assert!(!app.tabs[1].marked);
    }

    #[test]
    fn a_page_is_given_the_files_the_user_chose() {
        let at = site("given", &[("a.txt", "hello")]).to_file_path().unwrap();
        let mut app = window(data("<title>none</title><body style=margin:0><input type=file id=i style='display:block;height:40px'><script>for (const k of ['change','cancel']) i.addEventListener(k, () => document.title = k + i.files.length)</script>"));
        let until = |app: &mut App, holds: &dyn Fn(&App) -> bool| {
            while !holds(app) {
                let note = app.tabs[0].remote.rx.recv_timeout(Duration::from_secs(20)).expect("waited in vain for the page");
                app.note(0, note);
            }
        };
        over(&mut app, 30.0, 20.0);
        click(&mut app, MouseButton::Left);
        until(&mut app, &|app| app.choosing);
        // Tests have no chooser, which comes to the same as choosing nothing.
        while app.choosing {
            app.files_chosen();
        }
        assert!(app.notice.is_some());
        until(&mut app, &|app| app.tabs[0].title == "cancel0");
        // Files dropped on it are its own; those dropped beside it are gone to.
        over(&mut app, 30.0, 20.0);
        app.event(WindowEvent::HoveredFile(at.clone()));
        assert!(app.files_tick());
        app.event(WindowEvent::DroppedFile(at.clone()));
        assert!(!app.files_tick() && !app.files_tick());
        until(&mut app, &|app| app.tabs[0].title == "change1");
        over(&mut app, 30.0, 300.0);
        app.event(WindowEvent::HoveredFile(at.clone()));
        app.event(WindowEvent::HoveredFileCancelled);
        assert!(!app.files_tick());
        app.event(WindowEvent::DroppedFile(at.clone()));
        app.files_tick();
        until(&mut app, &|app| app.tabs[0].loading.is_some());
        arrive(&mut app);
        assert!(app.address.ends_with("a.txt"), "{}", app.address);
        // On the window's own bars it is no page's.
        point(&mut app, 5.0, 5.0);
        app.event(WindowEvent::DroppedFile(at));
        app.files_tick();
        assert!(app.tabs[0].loading.is_some());
    }

    #[test]
    fn the_caret_blinks_without_the_page_being_drawn_again() {
        let mut app = window(data("<body style=margin:0><input id=i autofocus style='position:absolute;left:0;top:0;font-size:30px'>"));
        over(&mut app, 50.0, 15.0);
        click(&mut app, MouseButton::Left);
        while app.tabs[0].frame.as_ref().is_none_or(|f| f.caret.is_none()) {
            let note = app.tabs[0].remote.rx.recv_timeout(Duration::from_secs(20)).expect("waited in vain for the page");
            app.note(0, note);
        }
        let (w, h) = (app.canvas.w as u32, app.canvas.h as u32);
        let draw = |app: &mut App| {
            app.render(w, h);
            app.caret_drawn();
            app.canvas.px.clone()
        };
        app.steady();
        let with = draw(&mut app);
        let next = app.blink().expect("it goes again");
        assert!(next > std::time::Instant::now() && app.canvas.px == with);
        // Its time over, it is gone, whether only it changes or all is drawn.
        app.caret_from -= Duration::from_millis(600);
        app.blink();
        let without = app.canvas.px.clone();
        let changed = with.iter().zip(&without).filter(|(a, b)| a != b).count();
        assert!(changed > 10 && changed < 200, "{changed}");
        // (On a busy machine its next turn may have come meanwhile.)
        app.caret_from = std::time::Instant::now() - Duration::from_millis(600);
        assert!(draw(&mut app) == without);
        // A key brings it back.
        app.steady();
        app.blink();
        assert!(app.canvas.px == with);
        // Behind another window there is none, and nothing to wake for.
        app.event(WindowEvent::Focused(false));
        assert!(draw(&mut app) == without && app.blink().is_none());
        app.event(WindowEvent::Focused(true));
        assert!(draw(&mut app) == with);
        // While the address is typed the caret is there.
        app.focus_address();
        app.selected = false;
        draw(&mut app);
        let own = app.caret.as_ref().unwrap();
        assert!((own.y as f32) < app.chrome());
    }

    #[test]
    fn a_file_is_chosen_to_be_opened() {
        let first = site("open", &[("a.html", A), ("b.html", B)]);
        let mut app = window(data("<title>One</title>one"));
        // The chooser answers off the window's thread: nothing chosen changes nothing.
        app.choosing = true;
        app.files.0.send((None, Some(Vec::new()))).unwrap();
        app.files_chosen();
        assert!(!app.choosing && app.tabs[0].loading.is_none());
        // A file chosen is gone to.
        app.files.0.send((None, Some(vec![first.to_file_path().unwrap()]))).unwrap();
        app.files_chosen();
        arrive(&mut app);
        assert_eq!((title(&app), app.address.as_str()), ("A", first.as_str()));
        // Where there is no chooser, the address field is where to say which file.
        app.files.0.send((None, None)).unwrap();
        app.files_chosen();
        assert!(app.editing && app.selected);
        assert!(app.status.as_deref().is_some_and(|s| s.contains("no file chooser")));
    }

    #[test]
    fn the_window_is_drawn_without_being_opened() {
        let first = site("snapshot", &[("a.html", A), ("b.html", B)]);
        let urls = [first.clone(), first.join("b.html").unwrap()];
        let view = snapshot(&urls, (640, 400), 1.0, 1.0, Some("view"));
        assert_eq!((view.w, view.h), (640, 400 + 108));
        let at = |c: &Canvas, x: usize, y: usize| c.px[y * c.w + x] & 0xFF_FFFF;
        assert_eq!(at(&view, 600, 300), 0xC8_0000, "the first page is the one on show");
        // At twice the scale everything is twice the size; a menu of the page opens on the page.
        let page = snapshot(&urls[1..], (640, 400), 2.0, 1.0, Some("page"));
        assert_eq!((page.w, page.h), (640, 400 + 216));
        // (Looked at beside its last entry, from below: without a printer it is an entry shorter.)
        assert_eq!(at(&page, 640 * 2 / 5 + 20, page.h - 4 - 10 - 28), 0xFF_FFFF);
        let plain = snapshot(&urls, (640, 400), 1.0, 1.5, Some("no such menu"));
        assert_eq!(at(&plain, 600, 300), 0xC8_0000);
        assert_ne!(view.px, plain.px);
    }

    #[test]
    fn small_things_have_their_names() {
        use crate::css::Cursor as C;
        assert_eq!(window_title(""), "Swish");
        assert_eq!(window_title("A page"), "A page - Swish");
        assert_eq!(key_name(&Key::Character("a".into())), "a");
        assert_eq!(key_name(&Key::Named(NamedKey::Space)), " ");
        assert_eq!(key_name(&Key::Named(NamedKey::ArrowDown)), "ArrowDown");
        assert_eq!(key_name(&Key::Dead(None)), "Unidentified");
        for (ours, theirs) in [
            (C::Pointer, CursorIcon::Pointer),
            (C::Text, CursorIcon::Text),
            (C::Wait, CursorIcon::Wait),
            (C::EResize, CursorIcon::EwResize),
            (C::WResize, CursorIcon::EwResize),
            (C::NResize, CursorIcon::NsResize),
            (C::NeResize, CursorIcon::NeswResize),
            (C::SeResize, CursorIcon::NwseResize),
            (C::ColResize, CursorIcon::ColResize),
            (C::ZoomOut, CursorIcon::ZoomOut),
            (C::Auto, CursorIcon::Default),
        ] {
            assert_eq!(cursor_icon(ours), theirs);
        }
        // A site keeps its colour, and different sites mostly differ.
        assert_eq!(site_color("example.org"), site_color("example.org"));
        assert_ne!(site_color("example.org"), site_color("example.com"));
        assert_eq!(page_view((900.0, 600.0), 2.0, 1.5), (300.0, 200.0, 3.0));
    }

    // The bookmarks bar, the bubble, the lists and what the address field offers.
    include!("shell/places_tests.rs");
    // Bringing windows and tabs back.
    include!("shell/session_tests.rs");
    // Stopping a load.
    include!("shell/stop_tests.rs");
    // What the window does when a setting changes.
    include!("shell/prefs_tests.rs");
    include!("shell/download_tests.rs");
    // What pages ask with `alert`, `confirm` and `prompt`.
    include!("shell/dialog_tests.rs");
    // The menu for a place on the page.
    include!("shell/context_tests.rs");
    // Input methods.
    mod ime_tests {
        include!("shell/ime_tests.rs");
    }
}
