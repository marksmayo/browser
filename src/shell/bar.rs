//! The bookmarks in the window: the bar under the toolbar, the bubble that names a bookmark, and
//! the lists that open from them, from the menus and from the Back and Forward buttons.
//!
//! The bar shows what is in the "Bookmarks bar" folder, in the user's order: a bookmark is gone
//! to with a press (in a new tab with the middle button or with Ctrl), a folder opens as a list,
//! and what does not fit is behind a chevron at the end, beside "Other bookmarks". The other
//! button opens a menu for the bookmark there. F6 takes the keys to the bar.
//!
//! A bookmark or a folder is dragged (`Press`) along the bar, into and out of the lists that hang
//! from it, and into folders, which open as the pointer comes to them; so are a link of the page
//! and the address of the page on show, by the sign before it, which makes a new bookmark.
//!
//! A bookmark may be a script (`places::store::is_script`). It is never gone to: `run_mark` has
//! it run in the page on show, if that is a page of the web, and nothing calls that but the
//! user's choosing it here, from the bar, a list or its menu.
//!
//! A list (`Pop`) is a menu whose rows are made as it opens: the bookmarks of a folder (a folder
//! in it opens another beside it), the places a tab has been, the tabs and windows closed lately,
//! the places gone to lately. The rows of the window's own menus that end in "›" open one.
//!
//! Here too are the tabs closed lately (Ctrl+Shift+T opens them again, each with the places it
//! could go back to) and the windows, which are written down so that another window can open them.

use super::omnibox::{self, Line};
use super::*;
use crate::places::{self, How, Node, BAR, OTHER};

/// How high the bar is, in logical pixels.
pub(super) const BAR_ROW: f32 = 30.0;
const POP_ROW: f32 = 28.0;
const POP_RULE: f32 = 9.0;
const BUBBLE_W: f32 = 344.0;
const FOLDER: Color = Color { r: 214, g: 162, b: 66, a: 255 };

/// A part of the window that belongs to the places.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum At {
    /// One of the bookmarks or folders on the bar.
    Item(usize),
    /// The chevron at the end of the bar, behind which is what does not fit.
    More,
    /// "Other bookmarks", at the end of the bar.
    Other,
    /// An empty place of the bar.
    Strip,
    /// A list that is open (counted from the first opened), and the row of it.
    Pop(usize, Option<usize>),
    /// A part of the bookmark bubble: its fields in order, then the folder, Remove and Done; 255 is the rest of it.
    Bubble(u8),
    /// One of the places offered under the address field.
    Offer(usize),
}

/// What a row of a list does when it is chosen.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Does {
    Rule,
    /// Said, and not to be chosen.
    Nothing,
    Go(String),
    /// Run the bookmark, which is a script, in the page on show.
    Script(u64),
    /// Open the list of a folder beside this one.
    Folder(u64),
    /// Go so many places back (or on) in the tab.
    Hist(isize),
    /// Open a closed tab again.
    Tab(usize),
    /// Open a closed window again: the time it was closed at names it.
    Window(i64),
    Ctx(Ctx, u64),
    /// One of the browser's own pages, in a new tab.
    Page(&'static str),
    /// Put the bookmark of the bubble in this folder.
    Pick(u64),
    Act(Act),
}

/// What the menu of a bookmark or a folder offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ctx {
    Open,
    Run,
    NewTab,
    NewWindow,
    Private,
    OpenAll,
    Edit,
    Delete,
    NewFolder,
    Sort,
    Cut,
    Copy,
    Paste,
}

#[derive(Clone, Debug, PartialEq)]
enum Icon {
    None,
    Folder,
    Site(String),
    Script,
}

#[derive(Clone, Debug)]
pub(super) struct Row {
    pub label: String,
    pub does: Does,
    icon: Icon,
    /// How far in the label begins: folders inside folders, in the list the bubble picks from.
    indent: f32,
    /// The bookmark or folder it stands for, whose menu the other button opens.
    node: Option<u64>,
}

impl Row {
    fn new(label: &str, does: Does) -> Row {
        Row { label: label.to_string(), does, icon: Icon::None, indent: 0.0, node: None }
    }

    fn rule() -> Row {
        Row::new("", Does::Rule)
    }

    fn place(url: &str, title: &str) -> Row {
        let label = if title.trim().is_empty() { places::store::bare(url).trim_end_matches('/') } else { title };
        Row { label: label.to_string(), does: Does::Go(url.to_string()), icon: Icon::Site(url.to_string()), indent: 0.0, node: None }
    }

    fn of(n: &Node) -> Row {
        match &n.url {
            Some(_) if n.is_script() => Row { icon: Icon::Script, node: Some(n.id), ..Row::new(if n.title.trim().is_empty() { "A script" } else { &n.title }, Does::Script(n.id)) },
            Some(url) => Row { node: Some(n.id), ..Row::place(url, &n.title) },
            None => Row { icon: Icon::Folder, node: Some(n.id), ..Row::new(n.label(), Does::Folder(n.id)) },
        }
    }

    fn chosen(&self) -> bool {
        !matches!(self.does, Does::Rule | Does::Nothing)
    }
}

/// A list that is open.
pub(super) struct Pop {
    pub rows: Vec<Row>,
    /// The row in hand.
    pub at: Option<usize>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    /// The first row that shows: a long list is rolled with the wheel and the arrows.
    first: usize,
    /// The folder whose bookmarks these are, and how many of them come before the first here.
    folder: Option<(u64, usize)>,
}

/// The bubble under the ribbon: the name of a bookmark and its tags (and, edited from the bar,
/// its address and keyword), the folder it is in, and buttons to take it out or be done.
pub(super) struct Bubble {
    pub id: u64,
    title: &'static str,
    pub fields: Vec<(&'static str, String)>,
    /// Which part has the keys: a field, then the folder, Remove, Done.
    pub focus: usize,
    line: Line,
    pub folder: (u64, String),
    /// Where its top right corner is.
    corner: (f32, f32),
}

/// A tab that was closed, to be opened again.
pub(super) struct Closed {
    pub history: Vec<Url>,
    pub pos: usize,
    pub title: String,
    pub index: usize,
}

/// Something being pressed that can be dragged to a place among the bookmarks.
struct Press {
    what: Held,
    by: By,
    from: (f32, f32),
    dragging: bool,
}

#[derive(Clone)]
enum Held {
    /// A bookmark or folder that is there already.
    Mark(Node),
    /// A page to be put there: its address and its name.
    Page(String, String),
}

/// What of the window was pressed.
#[derive(Clone, Copy, PartialEq)]
enum By {
    Bar,
    /// This row of this list.
    List(usize, usize),
    /// The sign at the beginning of the address field.
    Field,
    /// A link of the page, which has the press as well.
    Link,
}

/// Where what is dragged would go if it were let go now.
struct Spot {
    folder: u64,
    at: usize,
    mark: Mark,
}

/// How that place is shown.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    /// A part of the bar, into which it goes.
    Into(At),
    /// A line across the bar, here.
    Bar(f32),
    /// A row of a list, into which it goes.
    Row(usize, usize),
    /// A line across a list, here.
    Line(usize, f32),
}

/// What the window keeps for its places.
#[derive(Default)]
pub(super) struct Places {
    /// The bookmarks bar is shown.
    pub shown: bool,
    /// The state of the places and of the sites' pictures that the window last took in.
    seen: Option<(u64, u64)>,
    /// What is on the bar, and whether there are other bookmarks.
    pub items: Vec<Node>,
    other: bool,
    pub pops: Vec<Pop>,
    /// The lists were opened from this row of the window's menu, which stays open under them.
    sub_of: Option<usize>,
    pub bubble: Option<Bubble>,
    pub closed: Vec<Closed>,
    /// The caret and selection of the address.
    pub line: Line,
    pub drop: Option<omnibox::Offers>,
    /// How the load of this tab with this number was asked for, if not by a link.
    pub how: Option<(usize, u64, How)>,
    /// The load of this tab with this number came to nothing: it is not a place been to.
    pub failed: Option<(usize, u64)>,
    press: Option<Press>,
    /// The part of the bar that has the keys: a bookmark by its number, then the chevron and the other bookmarks.
    pub keys: Option<usize>,
    last_click: Option<(std::time::Instant, (f32, f32), u32)>,
    /// The windows asked for, where none are opened (in tests).
    pub spawned: Vec<String>,
    forced: bool,
}

impl Places {
    pub(super) fn new() -> Places {
        let shown = !cfg!(test) && crate::ext::profile_dir().is_some_and(|d| d.join("bookmarks-bar").exists());
        Places { shown, ..Places::default() }
    }
}

/// A page was loaded in a tab: it is a place been to, unless the load came to nothing.
pub(super) fn visited(p: &mut Places, tab: usize, id: u64, url: &Url) {
    let how = p.how.take().filter(|h| (h.0, h.1) == (tab, id)).map_or(How::Link, |h| h.2);
    if p.failed.take() == Some((tab, id)) {
        return;
    }
    places::visit_as(url, how);
}

/// The picture of a site, sixteen pixels a side: its own if it is known, else a badge in its colour with its initial.
pub(super) fn site_icon(c: &mut Canvas, fonts: &mut Fonts, bold: usize, url: &str, x: f32, y: f32, s: f32) {
    if let Some(icon) = crate::favicon::get(url) {
        c.image(&crate::layout::Image::new(icon.w, icon.h, icon.rgba.clone()), x, y, 16.0 * s, 16.0 * s);
        return;
    }
    let host = places::store::host_of(url).trim_start_matches("www.");
    rrect(c, x, y, x + 16.0 * s, y + 16.0 * s, 4.5 * s, if host.is_empty() { FAINT } else { site_color(host) });
    if let Some(ch) = host.chars().next() {
        let letter = ch.to_uppercase().to_string();
        let lw = fonts.measure(bold, 11.0 * s, &letter);
        c.text(fonts, bold, 11.0 * s, x + 8.0 * s - lw / 2.0, y + 12.0 * s, &letter, Color::WHITE, 0.0);
    }
}

/// A label as it fits in some room: cut short with an ellipsis if it is too long.
fn fitted(fonts: &mut Fonts, font: usize, size_px: f32, text: &str, room: f32) -> String {
    if fonts.measure(font, size_px, text) <= room {
        return text.to_string();
    }
    let mut cut = text.to_string();
    while cut.pop().is_some() {
        let short = format!("{}\u{2026}", cut.trim_end());
        if fonts.measure(font, size_px, &short) <= room {
            return short;
        }
    }
    String::new()
}

fn folder_icon(c: &mut Canvas, x: f32, y: f32, s: f32) {
    rrect(c, x + 1.0 * s, y + 2.0 * s, x + 8.0 * s, y + 7.0 * s, 1.5 * s, FOLDER);
    rrect(c, x + 1.0 * s, y + 4.0 * s, x + 15.0 * s, y + 14.0 * s, 2.0 * s, FOLDER);
}

/// The sign of a bookmark that is a script.
fn script_icon(c: &mut Canvas, fonts: &mut Fonts, bold: usize, x: f32, y: f32, s: f32) {
    rrect(c, x, y, x + 16.0 * s, y + 16.0 * s, 4.5 * s, INK);
    let lw = fonts.measure(bold, 9.0 * s, "js");
    c.text(fonts, bold, 9.0 * s, x + 8.0 * s - lw / 2.0, y + 11.0 * s, "js", Color::WHITE, 0.0);
}

/// The ribbon that stands for a bookmark.
pub(super) fn ribbon(c: &mut Canvas, cx: f32, mid: f32, s: f32, col: Color) {
    let (w, t, b) = (4.0 * s, mid - 6.0 * s, mid + 6.0 * s);
    c.fill_poly(&[(cx - w, t), (cx, t), (cx, b - w), (cx - w, b)], col);
    c.fill_poly(&[(cx, t), (cx + w, t), (cx + w, b), (cx, b - w)], col);
}

/// Where the things of the bar are: each bookmark that fits, the chevron, and "Other bookmarks".
struct Laid {
    items: Vec<(f32, f32)>,
    more: Option<(f32, f32)>,
    other: Option<(f32, f32)>,
}

impl App {
    /// How high the bookmarks bar is just now, in logical pixels.
    pub(super) fn bar_h(&self) -> f32 {
        if self.places.shown && self.app.is_none() { BAR_ROW } else { 0.0 }
    }

    /// Where the bar begins and ends, down the window.
    fn bar_span(&self) -> (f32, f32) {
        ((apps::chrome_h(self.app.is_some()) * self.scale).round() - 1.0, self.chrome())
    }

    /// Take in what has changed among the places: what is on the bar, which pages are marked,
    /// and anything the store has to say.
    pub(super) fn places_tick(&mut self) {
        if self.places.sub_of.is_some() && self.menu.is_none() {
            self.places.pops.clear();
            self.places.sub_of = None;
        }
        if !self.editing && self.places.drop.is_some() {
            self.places.drop = None;
        }
        // A window that is only drawn, not opened, reads the places if it has a bar to draw.
        if !self.live && !cfg!(test) && self.places.shown && !self.places.forced {
            self.places.forced = true;
            places::with(|_| ());
        }
        let now = (places::generation(), crate::favicon::generation());
        if self.places.seen == Some(now) {
            return;
        }
        let Some((items, other)) = places::peek(|s| (s.tree.roots[0].kids.clone(), !s.tree.roots[1].kids.is_empty())) else { return };
        self.places.seen = Some(now);
        (self.places.items, self.places.other) = (items, other);
        self.pops_renew();
        for tab in &mut self.tabs {
            if let Some(url) = &tab.url {
                tab.marked = places::marked(url);
            }
        }
        if let Some(said) = places::said().pop() {
            self.notice = Some((said, std::time::Instant::now()));
        }
        self.redraw();
    }

    fn bar_laid(&mut self) -> Laid {
        self.places_tick();
        let (s, w) = (self.scale, self.canvas.w as f32);
        let (font, size_px) = (self.ui_font, 12.5 * s);
        let mut end = w - 6.0 * s;
        let other = self.places.other.then(|| {
            let lw = self.fonts.measure(font, size_px, "Other bookmarks") + 38.0 * s;
            end -= lw + 4.0 * s;
            (end + 4.0 * s, end + 4.0 * s + lw)
        });
        let widths: Vec<f32> = self.places.items.iter().map(|n| if n.title.trim().is_empty() && !n.is_folder() { 32.0 * s } else { self.fonts.measure(font, size_px, n.label()).min(150.0 * s) + 38.0 * s }).collect();
        let total: f32 = widths.iter().map(|w| w + 2.0 * s).sum();
        // If they do not all fit, room is kept for the chevron.
        let room = if 6.0 * s + total > end { end - 30.0 * s } else { end };
        let (mut x, mut items) = (6.0 * s, Vec::new());
        for w in widths {
            if x + w > room {
                break;
            }
            items.push((x, x + w));
            x += w + 2.0 * s;
        }
        let more = (items.len() < self.places.items.len()).then_some((end - 28.0 * s, end));
        Laid { items, more, other }
    }

    /// Where what is being dragged would go: into the folder the pointer is well inside of, or
    /// else between the two bookmarks it is nearest to. Nothing goes into itself.
    fn drop_spot(&mut self) -> Option<Spot> {
        let what = self.places.press.as_ref().filter(|p| p.dragging)?.what.clone();
        let fits = |folder: u64| match &what {
            Held::Mark(n) => n.find(folder).is_none(),
            Held::Page(..) => true,
        };
        let (x, y) = self.cursor;
        let well_in = |a: f32, b: f32, at: f32| at > a + (b - a) * 0.25 && at < b - (b - a) * 0.25;
        let into = |folder: u64, mark: Mark| fits(folder).then_some(Spot { folder, at: usize::MAX, mark });
        match self.places_at(x, y)? {
            At::Pop(level, _) => {
                let (folder, from) = self.places.pops[level].folder.filter(|f| fits(f.0))?;
                let shown = self.pop_rows(level);
                let &(i, top, bottom) = shown.iter().find(|r| y < r.2).or(shown.last())?;
                match self.places.pops[level].rows[i].does {
                    Does::Nothing => into(folder, Mark::Row(level, i)),
                    Does::Folder(id) if fits(id) && well_in(top, bottom, y) => into(id, Mark::Row(level, i)),
                    _ => {
                        let after = y > (top + bottom) / 2.0;
                        Some(Spot { folder, at: from + i + after as usize, mark: Mark::Line(level, if after { bottom } else { top }) })
                    }
                }
            }
            At::Other => into(OTHER, Mark::Into(At::Other)),
            At::More => into(BAR, Mark::Into(At::More)),
            At::Item(_) | At::Strip => {
                let laid = self.bar_laid();
                if let Some(i) = laid.items.iter().position(|r| well_in(r.0, r.1, x)) {
                    let node = &self.places.items[i];
                    if node.is_folder() && fits(node.id) {
                        return into(node.id, Mark::Into(At::Item(i)));
                    }
                }
                let at = laid.items.iter().filter(|r| (r.0 + r.1) / 2.0 < x).count();
                let s = self.scale;
                let line = laid.items.get(at).map_or(laid.items.last().map_or(6.0 * s, |r| r.1 + 1.0 * s), |r| r.0 - 1.0 * s);
                Some(Spot { folder: BAR, at, mark: Mark::Bar(line) })
            }
            _ => None,
        }
    }

    /// Something is being dragged and the pointer moved: the folder it has come to opens.
    /// Answers whether the pointer is the places' own just now.
    fn drag_over(&mut self) -> bool {
        let (x, y) = self.cursor;
        let at = self.places_at(x, y);
        let (rows, folder, x0) = match at {
            Some(At::Pop(..)) => {
                self.pops_hover();
                return true;
            }
            Some(At::Item(_) | At::Strip | At::More | At::Other) => {
                let (spot, laid) = (self.drop_spot(), self.bar_laid());
                match spot.map(|s| s.mark) {
                    Some(Mark::Into(At::Item(i))) => (App::folder_rows(self.places.items[i].id), (self.places.items[i].id, 0), laid.items[i].0),
                    Some(Mark::Into(At::Other)) => (App::folder_rows(OTHER), (OTHER, 0), laid.other.map_or(x, |o| o.0)),
                    Some(Mark::Into(At::More)) => (self.more_rows(&laid), (BAR, laid.items.len()), laid.more.map_or(x, |m| m.0)),
                    _ => {
                        self.pops_close();
                        return true;
                    }
                }
            }
            // A link dragged over the page is the page's still; a bookmark is ours wherever it is.
            _ => return self.places.press.as_ref().is_some_and(|p| p.by != By::Link),
        };
        if self.places.pops.first().and_then(|p| p.folder) != Some(folder) {
            self.pops_close();
            self.pop_open(rows, (x0, self.chrome()), false);
            self.places.pops[0].folder = Some(folder);
        }
        true
    }

    /// What was dragged was let go: it goes to where the mark is.
    fn drag_end(&mut self, press: Press) {
        self.places.press = Some(press);
        let spot = self.drop_spot();
        let Some((press, spot)) = self.places.press.take().zip(spot) else { return };
        if matches!(spot.mark, Mark::Into(_) | Mark::Bar(_)) {
            self.pops_close();
        }
        match press.what {
            Held::Mark(node) => {
                places::change(|t, _| t.move_to(node.id, spot.folder, spot.at));
            }
            Held::Page(url, title) => {
                let made = places::change(|t, now| t.add(spot.folder, Some(spot.at), &title, Some(&url), now)).flatten();
                if let Some(id) = made {
                    let corner = self.corner_here();
                    self.bubble_open(id, "Bookmark added", false, corner);
                }
            }
        }
        self.places_tick();
    }

    fn more_rows(&self, laid: &Laid) -> Vec<Row> {
        self.places.items[laid.items.len()..].iter().map(Row::of).collect()
    }

    /// The parts of the bar the keys go through, and where each begins.
    fn bar_parts(&mut self) -> Vec<(At, f32)> {
        let laid = self.bar_laid();
        let items = laid.items.iter().enumerate().map(|(i, r)| (At::Item(i), r.0));
        items.chain(laid.more.map(|r| (At::More, r.0))).chain(laid.other.map(|r| (At::Other, r.0))).collect()
    }

    /// A key went down while the bar has the keys. `None` if it is for the rest of the window,
    /// which then has the keys again.
    fn bar_key(&mut self, key: &Key) -> Option<bool> {
        let parts = self.bar_parts();
        let at = self.places.keys.unwrap_or(0).min(parts.len().saturating_sub(1));
        let Some(&(part, x)) = parts.get(at) else {
            self.places.keys = None;
            return None;
        };
        let aside = self.mods.control_key();
        let node = match part {
            At::Item(i) => self.places.items.get(i).cloned(),
            _ => None,
        };
        let below = (x, self.chrome());
        match key {
            Key::Named(NamedKey::ArrowRight) => self.places.keys = Some((at + 1) % parts.len()),
            Key::Named(NamedKey::ArrowLeft) => self.places.keys = Some((at + parts.len() - 1) % parts.len()),
            Key::Named(NamedKey::Home) => self.places.keys = Some(0),
            Key::Named(NamedKey::End) => self.places.keys = Some(parts.len() - 1),
            Key::Named(NamedKey::Enter | NamedKey::Space | NamedKey::ArrowDown) => {
                let down = matches!(key, Key::Named(NamedKey::ArrowDown));
                match node {
                    Some(n) if n.is_folder() => self.pop_marks(n.id, below, true),
                    Some(_) if down => {}
                    Some(n) => {
                        self.places.keys = None;
                        self.go_node(&n, aside);
                    }
                    None if part == At::Other => self.pop_marks(OTHER, below, true),
                    None => self.pop_more(below, true),
                }
            }
            Key::Named(NamedKey::ContextMenu) => {
                let rows = self.ctx_rows(node.as_ref());
                self.pop_open(rows, below, true);
            }
            Key::Named(NamedKey::Escape | NamedKey::F6 | NamedKey::Tab) => self.places.keys = None,
            Key::Named(NamedKey::Alt | NamedKey::Control | NamedKey::Shift) => {}
            _ => {
                self.places.keys = None;
                self.redraw();
                return None;
            }
        }
        self.redraw();
        Some(false)
    }

    /// The part of the places' own at a point of the window, if there is one.
    pub(super) fn places_at(&mut self, x: f32, y: f32) -> Option<At> {
        if let Some(at) = self.pops_at(x, y) {
            return Some(at);
        }
        if let Some(part) = self.bubble_part(x, y) {
            return Some(At::Bubble(part));
        }
        if let Some(i) = self.drop_at(x, y) {
            return Some(At::Offer(i));
        }
        let (top, bottom) = self.bar_span();
        if self.bar_h() == 0.0 || y < top + 1.0 || y >= bottom {
            return None;
        }
        let laid = self.bar_laid();
        if let Some(i) = laid.items.iter().position(|r| x >= r.0 && x < r.1) {
            return Some(At::Item(i));
        }
        if laid.more.is_some_and(|r| x >= r.0 && x < r.1) {
            return Some(At::More);
        }
        if laid.other.is_some_and(|r| x >= r.0 && x < r.1) {
            return Some(At::Other);
        }
        Some(At::Strip)
    }

    // ------------------------------------------------------------ lists

    fn pop_new(&mut self, rows: Vec<Row>, at: (f32, f32), beside: Option<f32>) -> Pop {
        let (s, font) = (self.scale, self.ui_font);
        let mut w = 0.0f32;
        for r in &rows {
            let extra = r.indent + if r.icon == Icon::None { 0.0 } else { 24.0 } + if matches!(r.does, Does::Folder(_)) { 18.0 } else { 0.0 };
            w = w.max(self.fonts.measure(font, 13.0 * s, &r.label) + extra * s);
        }
        let w = (w + 28.0 * s).clamp(190.0 * s, 380.0 * s);
        let (cw, ch) = (self.canvas.w as f32, self.canvas.h as f32);
        let full = rows.iter().map(|r| if r.does == Does::Rule { POP_RULE } else { POP_ROW }).sum::<f32>() * s + 10.0 * s;
        let h = full.min(ch - 8.0 * s).max(POP_ROW * s);
        let x0 = if at.0 + w > cw - 2.0 * s { beside.map_or(cw - w - 2.0 * s, |b| b - w) } else { at.0 }.max(0.0).round();
        let y0 = if at.1 + h > ch { (ch - h - 2.0 * s).max(0.0) } else { at.1 }.round();
        Pop { rows, at: None, x0, y0, x1: x0 + w, y1: y0 + h, first: 0, folder: None }
    }

    /// Open the list of a folder by itself.
    fn pop_marks(&mut self, folder: u64, at: (f32, f32), first: bool) {
        self.pop_open(App::folder_rows(folder), at, first);
        self.places.pops[0].folder = Some((folder, 0));
    }

    /// Open the list of what does not fit on the bar.
    fn pop_more(&mut self, at: (f32, f32), first: bool) {
        let laid = self.bar_laid();
        self.pop_open(self.more_rows(&laid), at, first);
        self.places.pops[0].folder = Some((BAR, laid.items.len()));
    }

    /// The bookmarks have changed: the lists of them that are open show what there is now.
    fn pops_renew(&mut self) {
        for level in 0..self.places.pops.len() {
            let Some((id, from)) = self.places.pops[level].folder else { continue };
            if places::with(|s| s.tree.find(id).is_none()) {
                self.places.pops.truncate(level);
                break;
            }
            let mut rows = App::folder_rows(id);
            rows.drain(..from.min(rows.len() - 1));
            let (at, first, x0, y0) = { let p = &self.places.pops[level]; (p.at, p.first, p.x0, p.y0) };
            let pop = self.pop_new(rows, (x0, y0), None);
            let last = pop.rows.len() - 1;
            self.places.pops[level] = Pop { at: at.filter(|&a| a <= last), first: first.min(last), folder: Some((id, from)), ..pop };
        }
    }

    /// The rows of a list that show: which each is, and where its top and bottom are.
    fn pop_rows(&self, level: usize) -> Vec<(usize, f32, f32)> {
        let Some(p) = self.places.pops.get(level) else { return Vec::new() };
        let s = self.scale;
        let (mut y, mut out) = (p.y0 + 5.0 * s, Vec::new());
        for (i, r) in p.rows.iter().enumerate().skip(p.first) {
            let h = if r.does == Does::Rule { POP_RULE } else { POP_ROW } * s;
            if y + h > p.y1 - 4.0 * s {
                break;
            }
            out.push((i, y, y + h));
            y += h;
        }
        out
    }

    fn pops_at(&self, x: f32, y: f32) -> Option<At> {
        for level in (0..self.places.pops.len()).rev() {
            let p = &self.places.pops[level];
            if x >= p.x0 && x < p.x1 && y >= p.y0 && y < p.y1 {
                let row = self.pop_rows(level).into_iter().find(|r| y >= r.1 && y < r.2).map(|r| r.0);
                return Some(At::Pop(level, row));
            }
        }
        None
    }

    /// Open a list by itself, in place of any that are open.
    fn pop_open(&mut self, rows: Vec<Row>, at: (f32, f32), first: bool) {
        let mut pop = self.pop_new(rows, at, None);
        if first {
            pop.at = pop.rows.iter().position(Row::chosen);
        }
        self.places.pops = vec![pop];
        self.places.sub_of = None;
        self.places.bubble = None;
        self.drop_close();
        self.tabs[self.active].remote.send(Cmd::Leave);
        self.tabs[self.active].link = None;
        self.status = None;
        self.redraw();
    }

    /// Put the lists away, and with them the window's menu if they were opened from it.
    pub(super) fn pops_close(&mut self) {
        if !self.places.pops.is_empty() {
            self.places.pops.clear();
            if self.places.sub_of.take().is_some() {
                self.menu = None;
            }
            self.redraw();
        }
    }

    fn folder_rows(id: u64) -> Vec<Row> {
        let kids = places::with(|s| s.tree.find(id).map(|n| n.kids.clone())).unwrap_or_default();
        if kids.is_empty() { vec![Row::new("(empty)", Does::Nothing)] } else { kids.iter().map(Row::of).collect() }
    }

    /// Open the list of a folder beside the row of a list that names it.
    fn pop_folder(&mut self, level: usize, row: usize, id: u64, first: bool) {
        let Some((_, top, _)) = self.pop_rows(level).into_iter().find(|r| r.0 == row) else { return };
        let (x0, x1) = (self.places.pops[level].x0, self.places.pops[level].x1);
        self.places.pops.truncate(level + 1);
        self.places.pops[level].at = Some(row);
        let s = self.scale;
        let mut pop = self.pop_new(App::folder_rows(id), (x1 - 4.0 * s, top - 5.0 * s), Some(x0 + 4.0 * s));
        if first {
            pop.at = pop.rows.iter().position(Row::chosen);
        }
        pop.folder = Some((id, 0));
        self.places.pops.push(pop);
        self.redraw();
    }

    /// The pointer moved while lists are open. Answers whether that was all there is to it.
    fn pops_hover(&mut self) -> bool {
        let (x, y) = self.cursor;
        match self.pops_at(x, y) {
            Some(At::Pop(level, row)) => {
                let row = row.filter(|&r| self.places.pops[level].rows[r].chosen());
                if self.places.pops[level].at != row || self.places.pops.len() > level + 1 {
                    let folder = row.and_then(|r| match self.places.pops[level].rows[r].does {
                        Does::Folder(id) => Some((r, id)),
                        _ => None,
                    });
                    match folder {
                        Some((r, id)) if self.places.pops[level].at != Some(r) || self.places.pops.len() == level + 1 => self.pop_folder(level, r, id, false),
                        Some(_) => {}
                        None => {
                            // Off the rows, the folder that is open stays open.
                            if row.is_some() {
                                self.places.pops.truncate(level + 1);
                                self.places.pops[level].at = row;
                            }
                        }
                    }
                    self.redraw();
                }
                true
            }
            _ => {
                // Back on the menu the lists were opened from, at another row: they close.
                if let (Some(from), Some(panel)) = (self.places.sub_of, self.panel()) {
                    let on_titles = y < menu::BAR_H * self.scale;
                    if on_titles || (panel.holds(x, y) && panel.row_at(x, y).is_some_and(|r| r != from)) {
                        self.places.pops.clear();
                        self.places.sub_of = None;
                        self.redraw();
                        return false;
                    }
                }
                true
            }
        }
    }

    /// Choose a row of a list: `aside` asks for a new tab.
    fn pop_choose(&mut self, level: usize, row: usize, aside: bool) {
        let Some(r) = self.places.pops.get(level).and_then(|p| p.rows.get(row)).cloned() else { return };
        match r.does {
            Does::Rule | Does::Nothing => return,
            Does::Folder(id) if aside => {
                self.pops_close();
                return self.open_all(id);
            }
            Does::Folder(id) => return self.pop_folder(level, row, id, true),
            _ => {}
        }
        self.pops_close();
        match r.does {
            Does::Go(url) => self.go_marked(&url, aside),
            Does::Script(id) => self.run_mark(id),
            Does::Hist(by) if aside => self.hist_aside(by),
            Does::Hist(by) => {
                let i = self.active;
                let to = self.tabs[i].hist_pos as isize + by;
                if to >= 0 && (to as usize) < self.tabs[i].history.len() {
                    self.tabs[i].hist_pos = to as usize;
                    let url = self.tabs[i].history[to as usize].clone();
                    self.load_tab(i, url, false);
                }
            }
            Does::Tab(i) => self.reopen(Some(i)),
            Does::Window(at) => self.reopen_window(at),
            Does::Page(address) => self.open(address),
            Does::Pick(folder) => self.bubble_move(folder),
            Does::Act(act) => {
                self.run(act);
            }
            Does::Ctx(what, id) => self.ctx(what, id),
            Does::Rule | Does::Nothing | Does::Folder(_) => {}
        }
        self.redraw();
    }

    /// Go to a bookmark that was pressed, or run it if it is a script.
    fn go_node(&mut self, n: &Node, aside: bool) {
        match &n.url {
            Some(_) if n.is_script() => self.run_mark(n.id),
            Some(url) => self.go_marked(url, aside),
            None => {}
        }
    }

    /// Run a bookmark that is a script in the page on show, which the user has just chosen it
    /// for. One of the browser's own pages, or an app's window, is not for that; the page's
    /// thread, which knows best what it has, looks once more (`Page::run_mark`).
    fn run_mark(&mut self, id: u64) {
        let Some(code) = places::with(|s| s.tree.find(id)?.url.as_deref().and_then(places::store::script)) else { return };
        let tab = &self.tabs[self.active];
        match tab.url.clone().filter(|u| places::runs_in(u) && tab.loading.is_none() && self.app.is_none()) {
            Some(page) => tab.remote.send(Cmd::Mark { code, page }),
            None => self.notice = Some((places::NO_PAGE.to_string(), std::time::Instant::now())),
        }
        self.redraw();
    }

    /// Open what is in a folder, each page in a tab of its own.
    fn open_all(&mut self, id: u64) {
        let pages = places::with(|s| places::pages::pages_of(&s.tree, &[id]));
        for url in pages.iter().take(places::pages::AT_ONCE) {
            self.go_marked(url, true);
        }
        if pages.len() > places::pages::AT_ONCE {
            self.notice = Some((format!("The first {} of {} were opened", places::pages::AT_ONCE, pages.len()), std::time::Instant::now()));
        }
    }

    /// Open a place the tab has been, so many back or on, in a tab of its own.
    fn hist_aside(&mut self, by: isize) {
        let tab = &self.tabs[self.active];
        let Some(url) = tab.hist_pos.checked_add_signed(by).and_then(|i| tab.history.get(i)).cloned() else { return };
        self.tabs.push(Tab::new(&self.wake));
        self.load_tab(self.tabs.len() - 1, url, true);
    }

    /// Where a bubble hangs that is for something at the pointer.
    fn corner_here(&self) -> (f32, f32) {
        ((self.cursor.0 + BUBBLE_W * self.scale * 0.5).max(BUBBLE_W * self.scale + 8.0), self.chrome().min(self.cursor.1.max(self.bar_span().0)) + 4.0)
    }

    /// The page address that the clipboard holds, if that is what is on it.
    fn clip_address(&self) -> Option<String> {
        let text = crate::interact::paste(&self.clip);
        let text = text.trim();
        Url::parse(text).ok().filter(|u| places::runs_in(u) && !text.contains(char::is_whitespace)).map(|u| u.to_string())
    }

    /// Go to a bookmark that is a page: in this tab, or in a new one beside it.
    fn go_marked(&mut self, url: &str, aside: bool) {
        let Some(url) = Url::parse(url).ok().filter(|u| !places::store::is_script(u.as_str())) else { return };
        let i = if aside {
            self.tabs.push(Tab::new(&self.wake));
            self.tabs.len() - 1
        } else {
            self.active
        };
        self.load_tab(i, url, true);
        self.places.how = Some((i, self.tabs[i].load_id, How::Marked));
    }

    /// Open an address in a window of its own.
    fn open_window(&mut self, url: &str, private: bool, reopen: Option<i64>) {
        if cfg!(test) {
            self.places.spawned.push(format!("{}{url}{}", if private { "private " } else { "" }, reopen.map(|at| format!("reopen {at}")).unwrap_or_default()));
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let mut cmd = std::process::Command::new(exe);
        if private {
            cmd.arg("--private");
        }
        if !url.is_empty() {
            cmd.arg(url);
        }
        if let Some(at) = reopen {
            cmd.env("SWISH_REOPEN", at.to_string());
        }
        if let Err(e) = cmd.spawn() {
            eprintln!("error: no new window: {e}");
        }
    }

    /// The menu of a bookmark or a folder, or (with none) of the bar itself.
    fn ctx_rows(&mut self, node: Option<&Node>) -> Vec<Row> {
        let paste = self.clip_address().is_some() || places::with(|s| !s.clip.0.is_empty());
        let paste = |id: u64| Row::new("Paste", if paste { Does::Ctx(Ctx::Paste, id) } else { Does::Nothing });
        let Some(n) = node else {
            return vec![
                Row::new("Bookmark this page\u{2026}", Does::Act(Act::Mark)),
                Row::new("New folder\u{2026}", Does::Ctx(Ctx::NewFolder, BAR)),
                paste(BAR),
                Row::rule(),
                Row::new("Show all bookmarks", Does::Act(Act::Bookmarks)),
                Row::new("Hide bookmarks bar", Does::Act(Act::MarksBar)),
            ];
        };
        let id = n.id;
        let mut rows = if n.is_folder() {
            let count = n.kids.iter().filter(|k| !k.is_folder() && !k.is_script()).count();
            vec![if count == 0 { Row::new("Open all", Does::Nothing) } else { Row::new(&format!("Open all ({count})"), Does::Ctx(Ctx::OpenAll, id)) }]
        } else if n.is_script() {
            vec![Row::new("Run in this page", Does::Ctx(Ctx::Run, id))]
        } else {
            vec![Row::new("Open", Does::Ctx(Ctx::Open, id)), Row::new("Open in new tab", Does::Ctx(Ctx::NewTab, id)), Row::new("Open in new window", Does::Ctx(Ctx::NewWindow, id)), Row::new("Open in private window", Does::Ctx(Ctx::Private, id))]
        };
        rows.extend([Row::rule(), Row::new("Edit\u{2026}", Does::Ctx(Ctx::Edit, id)), Row::new("Delete", Does::Ctx(Ctx::Delete, id)), Row::rule(), Row::new("New folder\u{2026}", Does::Ctx(Ctx::NewFolder, id))]);
        if n.is_folder() {
            rows.push(Row::new("Sort by name", if n.kids.len() > 1 { Does::Ctx(Ctx::Sort, id) } else { Does::Nothing }));
        }
        rows.extend([Row::rule(), Row::new("Cut", Does::Ctx(Ctx::Cut, id)), Row::new("Copy", Does::Ctx(Ctx::Copy, id)), paste(id)]);
        rows
    }

    fn ctx(&mut self, what: Ctx, id: u64) {
        let Some((node, parent)) = places::with(|s| s.tree.find(id).cloned().map(|n| (n, s.tree.parent_of(id).map_or(BAR, |p| p.0)))) else { return };
        let url = node.url.clone().unwrap_or_default();
        // A script is not opened anywhere; its menu does not say so, and neither does this.
        if node.is_script() && matches!(what, Ctx::Open | Ctx::NewTab | Ctx::NewWindow | Ctx::Private) {
            return;
        }
        match what {
            Ctx::Run => self.run_mark(id),
            Ctx::Open => self.go_marked(&url, false),
            Ctx::NewTab => self.go_marked(&url, true),
            Ctx::NewWindow => self.open_window(&url, false, None),
            Ctx::Private => self.open_window(&url, true, None),
            Ctx::OpenAll => self.open_all(id),
            Ctx::Sort => {
                places::change(|t, _| t.sort(id, "name"));
            }
            Ctx::Cut | Ctx::Copy => {
                let text = places::copy(&[id], what == Ctx::Cut);
                crate::interact::copy(&mut self.clip, &text);
            }
            Ctx::Paste => {
                // Into a folder, or after a bookmark. An address copied elsewhere since is what is meant.
                let (into, at) = match places::with(|s| s.tree.parent_of(id)).filter(|_| !node.is_folder()) {
                    Some((folder, at)) => (folder, Some(at + 1)),
                    None => (id, None),
                };
                let ours = places::with(|s| !s.clip.0.is_empty() && s.clip.1 == crate::interact::paste(&self.clip));
                match self.clip_address().filter(|_| !ours) {
                    Some(url) => {
                        let title = places::store::bare(&url).trim_end_matches('/').to_string();
                        places::change(|t, now| t.add(into, at, &title, Some(&url), now));
                    }
                    None => {
                        places::paste(into, at);
                    }
                }
            }
            Ctx::Edit => {
                let corner = self.corner_here();
                self.bubble_open(id, if node.is_folder() { "Edit folder" } else { "Edit bookmark" }, true, corner);
            }
            Ctx::Delete => {
                places::remove(&[id]);
                self.notice = Some((format!("\u{201c}{}\u{201d} was deleted: Undo on the bookmarks page puts it back", node.label()), std::time::Instant::now()));
            }
            Ctx::NewFolder => {
                let into = if node.is_folder() { id } else { parent };
                if let Some(new) = places::change(|t, now| t.add(into, None, "New folder", None, now)).flatten() {
                    let corner = (self.corner_here().0, self.chrome() + 4.0);
                    self.bubble_open(new, "New folder", false, corner);
                }
            }
        }
        self.places_tick();
    }

    /// The places the tab can go back to, or on to: the nearest first.
    fn hist_rows(&self, back: bool) -> Vec<Row> {
        let tab = &self.tabs[self.active];
        let range: Vec<usize> = if back { (0..tab.hist_pos).rev().collect() } else { (tab.hist_pos + 1..tab.history.len()).collect() };
        range
            .into_iter()
            .take(16)
            .map(|i| {
                let url = tab.history[i].as_str();
                let title = places::peek(|s| s.history.find(url).map(|p| p.title.clone())).flatten().unwrap_or_default();
                Row { does: Does::Hist(i as isize - tab.hist_pos as isize), ..Row::place(url, &title) }
            })
            .collect()
    }

    /// The tabs and windows closed lately, the latest first.
    fn closed_rows(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = self.places.closed.iter().enumerate().rev().take(12).map(|(i, c)| Row { does: Does::Tab(i), ..Row::place(c.history[c.pos].as_str(), &c.title) }).collect();
        let windows = closed_windows();
        if !rows.is_empty() && !windows.is_empty() {
            rows.push(Row::rule());
        }
        for (at, tabs, title) in windows.into_iter().rev().take(6) {
            let label = if tabs == 1 { format!("Window: {title}") } else { format!("Window of {tabs} tabs: {title}") };
            rows.push(Row { icon: Icon::Folder, ..Row::new(&label, Does::Window(at)) });
        }
        if rows.is_empty() {
            rows.push(Row::new("Nothing was closed lately", Does::Nothing));
        }
        rows
    }

    fn recent_rows() -> Vec<Row> {
        let mut rows: Vec<Row> = places::with(|s| s.recent(12).into_iter().map(|(url, title)| Row::place(url, title)).collect());
        if rows.is_empty() {
            rows.push(Row::new("Nowhere yet", Does::Nothing));
        }
        rows.extend([Row::rule(), Row::new("Show all history", Does::Page("about:history"))]);
        rows
    }

    /// An entry of the window's menu that opens a list was chosen, or pointed at: open it beside
    /// the entry. Answers whether the entry was one of those.
    pub(super) fn sub_open(&mut self, act: Act, first: bool) -> bool {
        let (rows, folder) = match act {
            Act::Closed => (self.closed_rows(), None),
            Act::Recent => (App::recent_rows(), None),
            Act::MarksIn => (App::folder_rows(BAR), Some((BAR, 0))),
            Act::MarksOther => (App::folder_rows(OTHER), Some((OTHER, 0))),
            _ => return false,
        };
        let Some(row) = self.menu.as_ref().and_then(|m| m.rows.iter().position(|r| *r == Some(act))) else { return false };
        let Some(panel) = self.panel() else { return false };
        let s = self.scale;
        let mut pop = self.pop_new(rows, (panel.x1 - 4.0 * s, panel.rows[row].0 - 5.0 * s), Some(panel.x0 + 4.0 * s));
        if first {
            pop.at = pop.rows.iter().position(Row::chosen);
        }
        pop.folder = folder;
        self.places.pops = vec![pop];
        self.places.sub_of = Some(row);
        if let Some(m) = &mut self.menu {
            m.at = Some(row);
        }
        self.redraw();
        true
    }

    /// A key went down while lists are open.
    fn pops_key(&mut self, key: &Key) {
        let level = self.places.pops.len() - 1;
        let shown = self.pop_rows(level).len().max(1);
        let p = &mut self.places.pops[level];
        let n = p.rows.len();
        let able: Vec<usize> = (0..n).filter(|&i| p.rows[i].chosen()).collect();
        let step = |at: Option<usize>, back: bool| match (at, back) {
            (Some(a), false) => able.iter().copied().find(|&i| i > a).or(able.first().copied()),
            (Some(a), true) => able.iter().rev().copied().find(|&i| i < a).or(able.last().copied()),
            (None, false) => able.first().copied(),
            (None, true) => able.last().copied(),
        };
        match key {
            Key::Named(NamedKey::ArrowDown) => p.at = step(p.at, false),
            Key::Named(NamedKey::ArrowUp) => p.at = step(p.at, true),
            Key::Named(NamedKey::Home) => p.at = step(None, false),
            Key::Named(NamedKey::End) => p.at = step(None, true),
            Key::Named(NamedKey::ArrowRight) => {
                if let Some((row, Does::Folder(id))) = p.at.map(|a| (a, p.rows[a].does.clone())) {
                    self.pop_folder(level, row, id, true);
                }
            }
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                if let Some(row) = p.at {
                    let aside = self.mods.control_key();
                    self.pop_choose(level, row, aside);
                }
            }
            Key::Named(NamedKey::ContextMenu) => {
                if let Some((row, id)) = p.at.and_then(|a| Some((a, p.rows[a].node?))) {
                    let (x, y) = (p.x0 + 40.0 * self.scale, self.pop_rows(level).iter().find(|r| r.0 == row).map_or(0.0, |r| r.2));
                    self.pop_menu(id, (x, y), true);
                }
                return;
            }
            // Back to the list, or the menu, this one was opened from; the first is put away.
            Key::Named(NamedKey::ArrowLeft | NamedKey::Escape) => {
                if level > 0 || self.places.sub_of.is_some() {
                    self.places.pops.pop();
                    if self.places.pops.is_empty() {
                        self.places.sub_of = None;
                    }
                } else if matches!(key, Key::Named(NamedKey::Escape)) {
                    self.pops_close();
                }
            }
            _ => {}
        }
        // The row in hand is rolled into view.
        if let Some(p) = self.places.pops.get_mut(level) {
            if let Some(at) = p.at {
                if at < p.first {
                    p.first = at;
                } else if at >= p.first + shown {
                    p.first = at + 1 - shown;
                }
            }
        }
        self.redraw();
    }

    /// Open the menu of a bookmark in a list, in place of the lists.
    fn pop_menu(&mut self, id: u64, at: (f32, f32), first: bool) {
        if let Some(node) = places::with(|s| s.tree.find(id).cloned()) {
            self.pops_close();
            let rows = self.ctx_rows(Some(&node));
            self.pop_open(rows, at, first);
        }
    }

    // ------------------------------------------------------------ the bubble

    /// Open the bubble for a bookmark or folder. With `address`, a bookmark's address and keyword can be changed too.
    fn bubble_open(&mut self, id: u64, title: &'static str, address: bool, corner: (f32, f32)) {
        let Some((node, folder)) = places::with(|s| {
            let node = s.tree.find(id).cloned()?;
            let parent = s.tree.parent_of(id).map_or(BAR, |p| p.0);
            Some((node, (parent, s.tree.find(parent).map_or(String::new(), |p| p.title.clone()))))
        }) else {
            return;
        };
        let mut fields = vec![("Name", node.title.clone())];
        if let Some(url) = node.url.clone() {
            if address {
                fields.push(("Address", url));
            }
            fields.push(("Tags", node.tags.join(", ")));
            if address && !node.is_script() {
                fields.push(("Keyword", node.keyword.clone()));
            }
        }
        let mut line = Line::default();
        line.sync(&fields[0].1, true);
        self.pops_close();
        self.close_menu();
        if self.editing {
            self.sync_address();
        }
        let corner = (corner.0.min(self.canvas.w as f32 - 6.0 * self.scale), corner.1);
        self.places.bubble = Some(Bubble { id, title, fields, focus: 0, line, folder, corner });
        self.redraw();
    }

    /// Ctrl+D, or a press on the ribbon: the page is put among the bookmarks if it is not there,
    /// and the bubble opens to name it, move it or take it out again.
    pub(super) fn mark_page(&mut self) {
        let tab = &self.tabs[self.active];
        let Some(url) = tab.url.clone().filter(|u| u.as_str() != "about:blank") else { return };
        let title = tab.title.clone();
        let found = places::with(|s| s.tree.by_url(url.as_str()).map(|n| n.id));
        let (id, fresh) = match found {
            Some(id) => (id, false),
            None => match places::change(|t, now| t.add(BAR, None, &title, Some(url.as_str()), now)).flatten() {
                Some(id) => (id, true),
                None => return,
            },
        };
        self.tabs[self.active].marked = true;
        let (f, s) = (self.field(), self.scale);
        self.bubble_open(id, if fresh { "Bookmark added" } else { "Edit bookmark" }, false, (f.2, f.3 + 6.0 * s));
        self.places_tick();
    }

    /// Ctrl+Shift+D: every tab's page goes into a new folder, which the bubble then names.
    fn mark_all(&mut self) {
        let pages: Vec<(String, String)> = self.tabs.iter().filter_map(|t| Some((t.url.as_ref().filter(|u| u.as_str() != "about:blank")?.to_string(), t.title.clone()))).collect();
        if pages.is_empty() {
            return;
        }
        let name = format!("Tabs of {}", places::day(crate::cookies::now() + places::zone()).0);
        let made = places::change(|t, now| {
            let folder = t.add(BAR, None, &name, None, now)?;
            for (url, title) in &pages {
                t.add(folder, None, title, Some(url), now);
            }
            Some(folder)
        })
        .flatten();
        if let Some(folder) = made {
            let (f, s) = (self.field(), self.scale);
            self.bubble_open(folder, "All tabs bookmarked", false, (f.2, f.3 + 6.0 * s));
            self.places_tick();
        }
    }

    fn bubble_box(&self) -> Option<(f32, f32, f32, f32)> {
        let (b, s) = (self.places.bubble.as_ref()?, self.scale);
        let h = (44.0 + 38.0 * (b.fields.len() + 1) as f32 + 50.0) * s;
        Some((b.corner.0 - BUBBLE_W * s, b.corner.1, b.corner.0, b.corner.1 + h))
    }

    /// Where a part of the bubble is: a field, the folder, Remove or Done.
    fn bubble_rect(&self, part: usize) -> Option<(f32, f32, f32, f32)> {
        let (x0, y0, x1, y1) = self.bubble_box()?;
        let (n, s) = (self.places.bubble.as_ref()?.fields.len(), self.scale);
        if part <= n {
            let top = y0 + (44.0 + 38.0 * part as f32) * s;
            return Some((x0 + 82.0 * s, top, x1 - 14.0 * s, top + 30.0 * s));
        }
        let (top, bottom) = (y1 - 44.0 * s, y1 - 14.0 * s);
        Some(if part == n + 1 { (x1 - 180.0 * s, top, x1 - 100.0 * s, bottom) } else { (x1 - 92.0 * s, top, x1 - 14.0 * s, bottom) })
    }

    fn bubble_part(&self, x: f32, y: f32) -> Option<u8> {
        let (x0, y0, x1, y1) = self.bubble_box()?;
        if x < x0 || x >= x1 || y < y0 || y >= y1 {
            return None;
        }
        let n = self.places.bubble.as_ref()?.fields.len();
        Some((0..n + 3).find(|&p| self.bubble_rect(p).is_some_and(|r| x >= r.0 && x < r.2 && y >= r.1 && y < r.3)).map_or(255, |p| p as u8))
    }

    /// Put the bubble away. With `keep`, what its fields say is written down first.
    pub(super) fn bubble_close(&mut self, keep: bool) {
        let Some(b) = self.places.bubble.take() else { return };
        if keep {
            let said = |label: &str| b.fields.iter().find(|f| f.0 == label).map(|f| f.1.trim());
            places::change(|t, _| {
                t.edit(b.id, said("Name"), said("Address").filter(|u| places::store::may_mark(u)));
                if let Some(tags) = said("Tags") {
                    t.tag(b.id, tags);
                }
                if let Some(word) = said("Keyword") {
                    t.set_keyword(b.id, word);
                }
            });
        }
        self.places_tick();
        self.redraw();
    }

    fn bubble_remove(&mut self) {
        if let Some(b) = self.places.bubble.take() {
            places::remove(&[b.id]);
            self.places.seen = None;
            self.places_tick();
            self.redraw();
        }
    }

    fn bubble_move(&mut self, folder: u64) {
        let Some(id) = self.places.bubble.as_ref().map(|b| b.id) else { return };
        let name = places::change(|t, _| t.move_to(id, folder, usize::MAX).then(|| t.find(folder).map_or(String::new(), |f| f.title.clone()))).flatten();
        if let (Some(name), Some(b)) = (name, &mut self.places.bubble) {
            b.folder = (folder, name);
        }
        self.places_tick();
    }

    fn bubble_focus(&mut self, part: usize) {
        let Some(b) = &mut self.places.bubble else { return };
        b.focus = part;
        b.line = Line::default();
        if let Some(f) = b.fields.get(part) {
            b.line.sync(&f.1, true);
        }
        self.redraw();
    }

    /// The folders to choose from, under the bubble's folder row.
    fn bubble_folders(&mut self) {
        let Some((id, n)) = self.places.bubble.as_ref().map(|b| (b.id, b.fields.len())) else { return };
        let Some(r) = self.bubble_rect(n) else { return };
        let rows: Vec<Row> = places::with(|s| s.tree.folders()).into_iter().filter(|f| f.0 != id).map(|(fid, title, depth)| Row { label: title, does: Does::Pick(fid), icon: Icon::Folder, indent: depth as f32 * 14.0, node: None }).collect();
        let bubble = self.places.bubble.take();
        self.pop_open(rows, (r.0, r.3 + 2.0 * self.scale), true);
        self.places.bubble = bubble;
    }

    fn bubble_press(&mut self, part: u8) {
        let Some(n) = self.places.bubble.as_ref().map(|b| b.fields.len()) else { return };
        let part = part as usize;
        if part < n {
            if self.places.bubble.as_ref().is_some_and(|b| b.focus != part) {
                self.bubble_focus(part);
            }
            // The caret goes where the press was.
            let Some(r) = self.bubble_rect(part) else { return };
            let (font, size_px, s, x) = (self.ui_font, 13.0 * self.scale, self.scale, self.cursor.0);
            if let Some(b) = &mut self.places.bubble {
                let at = omnibox::index_at(&mut self.fonts, font, size_px, &b.fields[part].1, &b.line, r.2 - r.0 - 18.0 * s, x - r.0 - 9.0 * s);
                (b.line.caret, b.line.anchor) = (at, at);
                b.line.leave(&b.fields[part].1);
            }
        } else if part == n {
            self.bubble_focus(n);
            self.bubble_folders();
        } else if part == n + 1 {
            self.bubble_remove();
        } else if part == n + 2 {
            self.bubble_close(true);
        }
        self.redraw();
    }

    fn bubble_key(&mut self, key: &Key, text: Option<&str>) {
        let ctrl = self.mods.control_key() || self.mods.super_key();
        let shift = self.mods.shift_key();
        let Some((n, focus)) = self.places.bubble.as_ref().map(|b| (b.fields.len(), b.focus)) else { return };
        match key {
            Key::Named(NamedKey::Escape) => self.bubble_close(false),
            Key::Named(NamedKey::Tab) => self.bubble_focus(if shift { (focus + n + 2) % (n + 3) } else { (focus + 1) % (n + 3) }),
            Key::Named(NamedKey::Enter | NamedKey::Space) if focus == n => self.bubble_folders(),
            Key::Named(NamedKey::Enter | NamedKey::Space) if focus == n + 1 => self.bubble_remove(),
            Key::Named(NamedKey::Enter) => self.bubble_close(true),
            Key::Named(NamedKey::Space) if focus == n + 2 => self.bubble_close(true),
            _ if focus < n => {
                let Some(b) = &mut self.places.bubble else { return };
                let field = &mut b.fields[focus].1;
                match key {
                    Key::Character(c) if ctrl && !shift && Edit::of(c).is_some() => {
                        if let Some(what) = Edit::of(c) {
                            b.line.edit(field, what, &mut self.clip);
                        }
                    }
                    _ => {
                        b.line.key(field, key, text, ctrl, shift);
                    }
                }
                b.line.leave(field);
            }
            _ => {}
        }
        self.redraw();
    }

    // ------------------------------------------------------------ what was closed

    /// A tab is about to be closed: it is kept to be opened again.
    pub(super) fn tab_closing(&mut self, i: usize) {
        let tab = &self.tabs[i];
        if tab.history.is_empty() || tab.history.iter().all(|u| u.as_str() == "about:blank") {
            return;
        }
        self.places.closed.push(Closed { history: tab.history.clone(), pos: tab.hist_pos.min(tab.history.len() - 1), title: tab.title.clone(), index: i });
        if self.places.closed.len() > 25 {
            self.places.closed.remove(0);
        }
    }

    /// Open a closed tab again where it was, with the places it could go back to: the one
    /// asked for, or the last closed. With no tab to open, the window closed last is opened.
    fn reopen(&mut self, which: Option<usize>) {
        let closed = match which {
            Some(i) if i < self.places.closed.len() => self.places.closed.remove(i),
            Some(_) => return,
            None => match self.places.closed.pop() {
                Some(c) => c,
                None => {
                    if let Some((at, ..)) = closed_windows().pop() {
                        self.reopen_window(at);
                    }
                    return;
                }
            },
        };
        let i = closed.index.min(self.tabs.len());
        self.tabs.insert(i, Tab::new(&self.wake));
        let url = closed.history[closed.pos].clone();
        (self.tabs[i].history, self.tabs[i].hist_pos) = (closed.history, closed.pos);
        self.show(i);
        self.load_tab(i, url, false);
        self.sync_address();
        self.redraw();
    }

    fn reopen_window(&mut self, at: i64) {
        self.open_window("", false, Some(at));
    }

    /// The window is closing: its tabs are written down, so that it can be opened again from
    /// another. A private window leaves nothing.
    pub(super) fn places_end(&mut self) {
        places::flush();
        if places::private() || self.app.is_some() {
            return;
        }
        let blank = |t: &&Tab| t.history.iter().all(|u| u.as_str() == "about:blank");
        let active = self.tabs[..self.active.min(self.tabs.len())].iter().filter(|t| !blank(t)).count();
        let tabs: Vec<serde_json::Value> = self
            .tabs
            .iter()
            .filter(|t| !blank(t))
            .map(|t| {
                let from = t.history.len().saturating_sub(50);
                serde_json::json!({ "title": t.title, "pos": t.hist_pos.clamp(from, t.history.len() - 1) - from, "urls": t.history[from..].iter().map(Url::as_str).collect::<Vec<_>>() })
            })
            .collect();
        if tabs.is_empty() {
            return;
        }
        let window = serde_json::json!({ "at": crate::cookies::now(), "active": active.min(tabs.len() - 1), "tabs": tabs });
        places::keep_file("closed.json", |old| {
            let mut all = old.and_then(|t| serde_json::from_str::<Vec<serde_json::Value>>(&t).ok()).unwrap_or_default();
            all.push(window);
            let over = all.len().saturating_sub(8);
            all.drain(..over);
            Some(serde_json::Value::Array(all).to_string())
        });
    }

    /// The window has opened: if it was asked to be one that was closed, its tabs come back.
    pub(super) fn places_begin(&mut self) {
        if let Some(at) = std::env::var("SWISH_REOPEN").ok().and_then(|v| v.parse().ok()) {
            self.restore_window(at);
        }
    }

    /// Bring back the tabs of a window that was closed at a time, each with the places it could go back to.
    pub(super) fn restore_window(&mut self, at: i64) {
        let mut found = None;
        places::keep_file("closed.json", |old| {
            let mut all = serde_json::from_str::<Vec<serde_json::Value>>(&old?).ok()?;
            let i = all.iter().position(|w| w["at"].as_i64() == Some(at))?;
            found = Some(all.remove(i));
            Some(serde_json::Value::Array(all).to_string())
        });
        let Some(window) = found else { return };
        let mut n = 0;
        for tab in window["tabs"].as_array().into_iter().flatten() {
            let urls: Vec<Url> = tab["urls"].as_array().into_iter().flatten().filter_map(|u| Url::parse(u.as_str()?).ok()).collect();
            if urls.is_empty() {
                continue;
            }
            if n >= self.tabs.len() {
                self.tabs.push(Tab::new(&self.wake));
            }
            let pos = (tab["pos"].as_u64().unwrap_or(0) as usize).min(urls.len() - 1);
            let url = urls[pos].clone();
            (self.tabs[n].history, self.tabs[n].hist_pos) = (urls, pos);
            self.load_tab(n, url, false);
            n += 1;
        }
        if n > 0 {
            self.show((window["active"].as_u64().unwrap_or(0) as usize).min(n - 1));
            self.sync_address();
        }
        self.redraw();
    }

    // ------------------------------------------------------------ menus, keys and the pointer

    /// Do what one of the places' entries of the menus stands for.
    pub(super) fn places_run(&mut self, act: Act) {
        match act {
            Act::MarksBar => {
                self.places.shown = !self.places.shown;
                if let Some(file) = crate::ext::profile_dir().filter(|_| !cfg!(test)).map(|d| d.join("bookmarks-bar")) {
                    let _ = if self.places.shown { std::fs::create_dir_all(file.parent().unwrap()).and_then(|_| std::fs::write(&file, "shown\n")) } else { std::fs::remove_file(&file) };
                }
                self.places.seen = None;
                for i in 0..self.tabs.len() {
                    self.send_view(i);
                }
            }
            Act::MarkAll => self.mark_all(),
            Act::Reopen => self.reopen(None),
            Act::Port => {
                self.new_tab();
                self.load(Url::parse("about:bookmarks#port").unwrap(), true);
            }
            _ => {}
        }
        self.redraw();
    }

    /// A key went down or came up. Answers `None` if it is not for the places; otherwise
    /// whether the window is to close.
    pub(super) fn places_keys(&mut self, key: &Key, text: Option<&str>, pressed: bool) -> Option<bool> {
        if !pressed {
            return None;
        }
        self.places_tick();
        // Escape leaves what is being dragged where it was.
        if matches!(key, Key::Named(NamedKey::Escape)) && self.places.press.as_ref().is_some_and(|p| p.dragging) {
            self.places.press = None;
            self.redraw();
            return Some(false);
        }
        let ctrl = self.mods.control_key() || self.mods.super_key();
        let (shift, alt) = (self.mods.shift_key(), self.mods.alt_key());
        if !self.places.pops.is_empty() {
            if !matches!(key, Key::Named(NamedKey::Alt | NamedKey::Control | NamedKey::Shift)) {
                self.pops_key(key);
            }
            return Some(false);
        }
        if let Some(m) = &self.menu {
            // In the window's menu, on an entry that opens a list: the list opens.
            let act = m.at.and_then(|a| m.rows[a]).filter(|a| a.sub());
            return match (key, act) {
                (Key::Named(NamedKey::ArrowRight | NamedKey::Enter | NamedKey::Space), Some(act)) => {
                    self.sub_open(act, true);
                    Some(false)
                }
                _ => None,
            };
        }
        if self.places.bubble.is_some() {
            if !matches!(key, Key::Named(NamedKey::Alt | NamedKey::Control | NamedKey::Shift)) {
                self.bubble_key(key, text);
            }
            return Some(false);
        }
        if let (true, true, false, Key::Character(c)) = (ctrl, shift, alt, key) {
            let act = match c.to_ascii_lowercase().as_str() {
                "b" => Some(Act::MarksBar),
                "d" => Some(Act::MarkAll),
                "t" => Some(Act::Reopen),
                _ => None,
            };
            if let Some(act) = act {
                let quit = self.run(act);
                self.redraw();
                return Some(quit);
            }
        }
        if matches!(key, Key::Named(NamedKey::F6)) && self.places.keys.is_none() && self.app.is_none() && !ctrl && !alt {
            // From the page to the address, to the bar, and back to the page.
            if !self.editing {
                self.focus_address();
            } else {
                self.sync_address();
                self.places.keys = (self.bar_h() > 0.0 && !self.bar_parts().is_empty()).then_some(0);
                self.places.drop = None;
            }
            self.redraw();
            return Some(false);
        }
        if self.editing {
            return self.address_key(key, text);
        }
        if self.places.keys.is_some() {
            return self.bar_key(key);
        }
        None
    }

    /// Something other than a key happened. Answers whether it was for the places alone.
    pub(super) fn places_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let at = (position.x as f32, position.y as f32);
                if self.places.line.dragging {
                    self.cursor = at;
                    self.address_drag();
                    return true;
                }
                if let Some(p) = &mut self.places.press {
                    let far = 6.0 * self.scale;
                    p.dragging |= (at.0 - p.from.0).abs() > far || (at.1 - p.from.1).abs() > far;
                    if p.dragging {
                        self.cursor = at;
                        self.redraw();
                        return self.drag_over();
                    }
                }
                if !self.places.pops.is_empty() {
                    self.cursor = at;
                    return self.pops_hover();
                }
                if self.menu.is_some() {
                    // An entry of the menu that opens a list opens it when it is pointed at.
                    self.cursor = at;
                    let row = self.panel().and_then(|p| p.row_at(at.0, at.1).filter(|_| p.holds(at.0, at.1)));
                    if let Some(act) = row.and_then(|r| self.menu.as_ref()?.rows[r]).filter(|a| a.sub()) {
                        return self.sub_open(act, false);
                    }
                }
                false
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
                self.places_tick();
                // Whatever was being dragged was let go where the window did not hear of it.
                self.places.line.dragging = false;
                self.places.press = None;
                self.places.keys = None;
                let (x, y) = self.cursor;
                let hit = self.hit(x, y);
                let ctrl = self.mods.control_key();
                if !self.places.pops.is_empty() {
                    return match (hit, *button) {
                        // A bookmark in a list may be about to be dragged: it is chosen as the button comes up.
                        (Hit::Place(At::Pop(level, Some(row))), MouseButton::Left) if self.places.pops[level].rows[row].node.is_some() => {
                            let id = self.places.pops[level].rows[row].node.unwrap_or(0);
                            if let Some(node) = places::with(|s| s.tree.find(id).cloned()) {
                                self.places.press = Some(Press { what: Held::Mark(node), by: By::List(level, row), from: (x, y), dragging: false });
                            }
                            true
                        }
                        (Hit::Place(At::Pop(level, Some(row))), MouseButton::Left | MouseButton::Middle) => {
                            self.pop_choose(level, row, ctrl || *button == MouseButton::Middle);
                            true
                        }
                        // The other button on a bookmark in a list: the menu for it, in place of the lists.
                        (Hit::Place(At::Pop(level, Some(row))), MouseButton::Right) => {
                            if let Some(id) = self.places.pops[level].rows[row].node {
                                self.pop_menu(id, (x, y), false);
                            }
                            true
                        }
                        (Hit::Place(At::Pop(..)), _) => true,
                        _ => {
                            // Anywhere else puts the lists away; a press on the menu under them, or on the bar, still counts.
                            let sub = self.places.sub_of.is_some();
                            self.places.pops.clear();
                            self.places.sub_of = None;
                            self.redraw();
                            if sub {
                                return false;
                            }
                            !matches!(hit, Hit::Place(At::Item(_) | At::More | At::Other | At::Bubble(_))) || self.places_press(hit, *button)
                        }
                    };
                }
                if self.menu.is_some() {
                    return false;
                }
                self.places_press(hit, *button)
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                self.places.line.dragging = false;
                let Some(press) = self.places.press.take() else { return false };
                let aside = self.mods.control_key();
                // The page has the press of a link, so it hears of its end as well.
                let ours = press.by != By::Link;
                match (press.by, &press.what) {
                    _ if press.dragging => self.drag_end(press),
                    (By::Bar, Held::Mark(node)) => self.go_node(&node.clone(), aside),
                    (By::List(level, row), _) => self.pop_choose(level, row, aside),
                    (By::Field, _) => self.focus_address(),
                    _ => {}
                }
                self.redraw();
                ours
            }
            WindowEvent::MouseWheel { delta, .. } if !self.places.pops.is_empty() => {
                let down = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y < 0.0,
                    MouseScrollDelta::PixelDelta(p) => p.y < 0.0,
                };
                let level = match self.hit(self.cursor.0, self.cursor.1) {
                    Hit::Place(At::Pop(level, _)) => level,
                    _ => self.places.pops.len() - 1,
                };
                let shown = self.pop_rows(level).len();
                let p = &mut self.places.pops[level];
                p.first = if down { (p.first + 3).min(p.rows.len().saturating_sub(shown)) } else { p.first.saturating_sub(3) };
                self.places.pops.truncate(level + 1);
                self.redraw();
                true
            }
            WindowEvent::Focused(false) => {
                self.pops_close();
                self.drop_close();
                self.places.press = None;
                self.places.line.dragging = false;
                false
            }
            _ => false,
        }
    }

    /// A button went down with no list open. Answers whether the press was for the places.
    fn places_press(&mut self, hit: Hit, button: MouseButton) -> bool {
        let (x, y) = self.cursor;
        // A press outside the bubble puts it away, keeping what it says, and then counts for what it is on.
        if self.places.bubble.is_some() {
            match (hit, button) {
                (Hit::Place(At::Bubble(part)), MouseButton::Left) => self.bubble_press(part),
                (Hit::Place(At::Bubble(_)), _) => {}
                _ => {
                    self.bubble_close(true);
                    return self.places_press(hit, button);
                }
            }
            return true;
        }
        let bottom = self.chrome();
        match (hit, button) {
            (Hit::Place(At::Offer(i)), MouseButton::Left) => self.drop_go(i),
            (Hit::Place(At::Offer(_)), _) => {}
            (Hit::Address, MouseButton::Left) if self.editing => {
                let now = std::time::Instant::now();
                let again = self.places.last_click.is_some_and(|(t, p, _)| now - t < std::time::Duration::from_millis(500) && (p.0 - x).abs() < 4.0 && (p.1 - y).abs() < 4.0);
                let clicks = if again { self.places.last_click.map_or(1, |c| c.2 + 1) } else { 1 };
                self.places.last_click = Some((now, (x, y), clicks));
                self.address_press(clicks);
            }
            // The sign before the address can be dragged to the bar; let go where it is, it is a press on the field.
            (Hit::Address, MouseButton::Left) if x < self.field().0 + 32.0 * self.scale && self.tabs[self.active].url.as_ref().is_some_and(|u| u.as_str() != "about:blank") => {
                let tab = &self.tabs[self.active];
                let what = Held::Page(tab.url.as_ref().map_or(String::new(), Url::to_string), tab.title.clone());
                self.places.press = Some(Press { what, by: By::Field, from: (x, y), dragging: false });
            }
            (Hit::Page, MouseButton::Left) if self.bar_h() > 0.0 => {
                // A link of the page can be dragged to the bar. The page has the press all the same.
                if let Some(url) = self.tabs[self.active].link.as_ref().filter(|u| u.as_str() != "about:blank") {
                    let script = places::store::is_script(url.as_str());
                    let name = if script { "A script".to_string() } else { places::store::bare(url.as_str()).trim_end_matches('/').to_string() };
                    self.places.press = Some(Press { what: Held::Page(url.to_string(), name), by: By::Link, from: (x, y), dragging: false });
                }
                return false;
            }
            (Hit::Back | Hit::Forward, MouseButton::Middle) => self.hist_aside(if hit == Hit::Back { -1 } else { 1 }),
            (Hit::Back | Hit::Forward, MouseButton::Right) => {
                let rows = self.hist_rows(hit == Hit::Back);
                if !rows.is_empty() {
                    let x = if self.app.is_some() { 4.0 * self.scale } else { self.buttons().0[(hit == Hit::Forward) as usize] - 15.0 * self.scale };
                    self.pop_open(rows, (x, self.bar_span().0), false);
                }
            }
            (Hit::Place(At::Item(i)), _) => {
                let Some(node) = self.places.items.get(i).cloned() else { return true };
                let laid = self.bar_laid();
                let Some(&(x0, _)) = laid.items.get(i) else { return true };
                match (button, node.is_folder()) {
                    (MouseButton::Right, _) => {
                        let rows = self.ctx_rows(Some(&node));
                        self.pop_open(rows, (x, y), false);
                    }
                    (MouseButton::Left, true) if self.mods.control_key() => self.open_all(node.id),
                    (MouseButton::Left, folder) => {
                        if folder {
                            self.pop_marks(node.id, (x0, bottom), false);
                        }
                        self.places.press = Some(Press { what: Held::Mark(node), by: By::Bar, from: (x, y), dragging: false });
                    }
                    (MouseButton::Middle, true) => self.open_all(node.id),
                    (MouseButton::Middle, false) => self.go_marked(node.url.as_deref().unwrap_or_default(), true),
                    _ => {}
                }
            }
            (Hit::Place(At::More), MouseButton::Left) => {
                let laid = self.bar_laid();
                self.pop_more((laid.more.map_or(x, |m| m.0), bottom), false);
            }
            (Hit::Place(At::Other), MouseButton::Left) => {
                let laid = self.bar_laid();
                self.pop_marks(OTHER, (laid.other.map_or(x, |o| o.0), bottom), false);
            }
            (Hit::Place(At::Strip | At::More | At::Other), MouseButton::Right) => {
                let rows = self.ctx_rows(None);
                self.pop_open(rows, (x, y), false);
            }
            (Hit::Place(_), _) => {}
            _ => return false,
        }
        self.redraw();
        true
    }

    /// Show one of the places' things in a window that is only drawn, for a picture of it:
    /// "folder" (the first folder of the bar, open), "bookmark" (the bubble, if the page is a
    /// bookmark), "back" (where the tab has been) or "address=" and what to type there.
    pub(super) fn places_show(&mut self, name: &str) -> bool {
        places::with(|_| ());
        self.places_tick();
        if let Some(typed) = name.strip_prefix("address=") {
            self.focus_address();
            self.address = typed.to_string();
            self.selected = false;
            self.offer();
            return true;
        }
        match name {
            "folder" => {
                let laid = self.bar_laid();
                let Some(i) = self.places.items.iter().position(Node::is_folder).filter(|&i| i < laid.items.len()) else { return true };
                self.pop_marks(self.places.items[i].id, (laid.items[i].0, self.chrome()), true);
            }
            "bookmark" => {
                if self.tabs[self.active].url.as_ref().is_some_and(places::marked) {
                    self.mark_page();
                }
            }
            "back" => {
                let rows = self.hist_rows(true);
                let at = (self.buttons().0[0] - 15.0 * self.scale, self.bar_span().0);
                self.pop_open(rows, at, true);
            }
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------ drawing

    /// Draw the bar, the sites' pictures on the tabs, the places offered under the address, and the bubble.
    pub(super) fn places_draw(&mut self) {
        self.places_tick();
        let s = self.scale;
        // The tabs: a site's own picture goes over its badge.
        let (bar_h, tw) = ((menu::BAR_H * s).round(), self.tab_width());
        let cy = (bar_h + 6.0 * s + bar_h + TABS_H * s) / 2.0 + 1.0 * s;
        for i in 0..if self.app.is_some() { 0 } else { self.tabs.len() } {
            let tab = &self.tabs[i];
            let Some(icon) = tab.url.as_ref().filter(|_| tab.loading.is_none()).and_then(|u| crate::favicon::get(u.as_str())) else { continue };
            let x0 = TAB_LEFT * s + i as f32 * tw;
            let under = if i == self.active { PAPER } else if matches!(self.hover, Hit::Tab(j) | Hit::TabClose(j) if j == i) { INK_HOVER } else { INK };
            self.canvas.fill_rect(x0 + 11.0 * s, cy - 9.0 * s, x0 + 29.0 * s, cy + 9.0 * s, under);
            self.canvas.image(&crate::layout::Image::new(icon.w, icon.h, icon.rgba.clone()), x0 + 12.0 * s, cy - 8.0 * s, 16.0 * s, 16.0 * s);
        }
        if self.bar_h() > 0.0 {
            self.draw_bar();
        }
        self.draw_drop();
        self.draw_bubble();
    }

    fn draw_bar(&mut self) {
        let s = self.scale;
        let laid = self.bar_laid();
        let spot = self.drop_spot().map(|s| s.mark);
        let (top, bottom) = self.bar_span();
        let mid = ((top + bottom) / 2.0).round();
        let (font, bold, size_px) = (self.ui_font, self.ui_bold, 12.5 * s);
        let base = mid + size_px * 0.36;
        let hover = match self.hover {
            Hit::Place(at) => Some(at),
            _ => None,
        };
        let dragged = self.places.press.as_ref().filter(|p| p.dragging).and_then(|p| match &p.what {
            Held::Mark(n) => Some(n.id),
            Held::Page(..) => None,
        });
        let shown = laid.items.len();
        let keys = self.places.keys.map(|k| if k < shown { At::Item(k) } else if k == shown && laid.more.is_some() { At::More } else { At::Other });
        // What a part of the bar stands on: where the keys are and where something dragged would go, more strongly than under the pointer.
        let under = |at: At, held: bool| {
            if spot == Some(Mark::Into(at)) || keys == Some(at) { Some(EMBER_TINT) } else { (hover == Some(at) || held).then_some(PAPER_HOVER) }
        };
        let c = &mut self.canvas;
        for (i, &(x0, x1)) in laid.items.iter().enumerate() {
            let node = &self.places.items[i];
            if let Some(col) = under(At::Item(i), dragged == Some(node.id)) {
                rrect(c, x0, top + 4.0 * s, x1, bottom - 4.0 * s, 6.0 * s, col);
            }
            match &node.url {
                Some(_) if node.is_script() => script_icon(c, &mut self.fonts, bold, x0 + 8.0 * s, mid - 8.0 * s, s),
                Some(url) => site_icon(c, &mut self.fonts, bold, url, x0 + 8.0 * s, mid - 8.0 * s, s),
                None => folder_icon(c, x0 + 8.0 * s, mid - 8.0 * s, s),
            }
            if !node.title.trim().is_empty() || node.is_folder() {
                let label = fitted(&mut self.fonts, font, size_px, node.label(), x1 - 7.0 * s - x0 - 30.0 * s);
                c.text(&mut self.fonts, font, size_px, x0 + 30.0 * s, base, &label, TEXT, 0.0);
            }
        }
        if let Some((x0, x1)) = laid.more {
            if let Some(col) = under(At::More, false) {
                rrect(c, x0, top + 4.0 * s, x1, bottom - 4.0 * s, 6.0 * s, col);
            }
            for dx in [-3.0, 3.0] {
                let cx = (x0 + x1) / 2.0 + dx * s;
                line(c, (cx - 2.0 * s, mid - 4.0 * s), (cx + 2.0 * s, mid), 1.5 * s, TEXT);
                line(c, (cx + 2.0 * s, mid), (cx - 2.0 * s, mid + 4.0 * s), 1.5 * s, TEXT);
            }
        }
        if let Some((x0, x1)) = laid.other {
            if let Some(col) = under(At::Other, false) {
                rrect(c, x0, top + 4.0 * s, x1, bottom - 4.0 * s, 6.0 * s, col);
            }
            folder_icon(c, x0 + 8.0 * s, mid - 8.0 * s, s);
            c.text(&mut self.fonts, font, size_px, x0 + 30.0 * s, base, "Other bookmarks", TEXT, 0.0);
            c.fill_rect(x0 - 3.0 * s, top + 7.0 * s, x0 - 3.0 * s + s.max(1.0), bottom - 7.0 * s, RULE);
        }
        if self.places.items.is_empty() && laid.other.is_none() {
            c.text(&mut self.fonts, font, size_px, 14.0 * s, base, "Bookmarks put here show under the toolbar: Ctrl+D adds this page", MUTED, 0.0);
        }
        // Where a bookmark being dragged would go.
        if let Some(Mark::Bar(at)) = spot {
            c.fill_rect(at - 1.0 * s, top + 4.0 * s, at + 1.0 * s, bottom - 4.0 * s, EMBER);
        }
    }

    fn draw_bubble(&mut self) {
        let Some((x0, y0, x1, y1)) = self.bubble_box() else { return };
        let s = self.scale;
        let hover = match self.hover {
            Hit::Place(At::Bubble(p)) => Some(p as usize),
            _ => None,
        };
        let Some(b) = &self.places.bubble else { return };
        let (n, focus) = (b.fields.len(), b.focus);
        let rects: Vec<(f32, f32, f32, f32)> = (0..n + 3).filter_map(|p| self.bubble_rect(p)).collect();
        let (font, bold, size_px) = (self.ui_font, self.ui_bold, 13.0 * s);
        let c = &mut self.canvas;
        for k in 0..5 {
            let k = k as f32 * s;
            c.fill_rect(x0 - k, y0 - k + 3.0 * s, x1 + k, y1 + k + 3.0 * s, Color { r: 0, g: 0, b: 0, a: 9 });
        }
        rrect(c, x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0, 11.0 * s, FAINT);
        rrect(c, x0, y0, x1, y1, 10.0 * s, Color::WHITE);
        ribbon(c, x0 + 22.0 * s, y0 + 22.0 * s, s, EMBER);
        c.text(&mut self.fonts, bold, 14.0 * s, x0 + 36.0 * s, y0 + 27.0 * s, b.title, TEXT, 0.0);
        let labels = b.fields.iter().map(|f| f.0).chain(["Folder"]);
        for (part, label) in labels.enumerate() {
            let r = rects[part];
            let base = (r.1 + r.3) / 2.0 + size_px * 0.36;
            c.text(&mut self.fonts, font, size_px, x0 + 14.0 * s, base, label, MUTED, 0.0);
            rrect(c, r.0 - 1.0 * s, r.1 - 1.0 * s, r.2 + 1.0 * s, r.3 + 1.0 * s, 7.0 * s, if focus == part { EMBER } else if hover == Some(part) { MUTED } else { RULE });
            rrect(c, r.0, r.1, r.2, r.3, 6.0 * s, Color::WHITE);
            let old = c.set_clip(r.0 + 4.0 * s, r.1, r.2 - 4.0 * s, r.3);
            if part < n {
                let text = &b.fields[part].1;
                if focus == part {
                    omnibox::draw_line(c, &mut self.fonts, font, size_px, (r.0 + 9.0 * s, base, r.1 + 5.0 * s, r.3 - 5.0 * s, r.2 - r.0 - 18.0 * s), s, text, &b.line, None);
                } else {
                    c.text(&mut self.fonts, font, size_px, r.0 + 9.0 * s, base, text, TEXT, 0.0);
                }
            } else {
                folder_icon(c, r.0 + 8.0 * s, (r.1 + r.3) / 2.0 - 8.0 * s, s);
                c.text(&mut self.fonts, font, size_px, r.0 + 30.0 * s, base, &b.folder.1, TEXT, 0.0);
                let (cx, cy) = (r.2 - 14.0 * s, (r.1 + r.3) / 2.0);
                line(c, (cx - 4.0 * s, cy - 2.0 * s), (cx, cy + 2.0 * s), 1.5 * s, MUTED);
                line(c, (cx, cy + 2.0 * s), (cx + 4.0 * s, cy - 2.0 * s), 1.5 * s, MUTED);
            }
            c.restore_clip(old);
        }
        for (part, label) in [(n + 1, "Remove"), (n + 2, "Done")] {
            let r = rects[part];
            let done = part == n + 2;
            if focus == part {
                rrect(c, r.0 - 2.0 * s, r.1 - 2.0 * s, r.2 + 2.0 * s, r.3 + 2.0 * s, 9.0 * s, EMBER_TINT);
            }
            let fill = match (done, hover == Some(part)) {
                (true, false) => EMBER,
                (true, true) => Color { r: 240, g: 92, b: 40, a: 255 },
                (false, false) => FIELD,
                (false, true) => RULE,
            };
            rrect(c, r.0, r.1, r.2, r.3, 7.0 * s, fill);
            let lw = self.fonts.measure(bold, 12.5 * s, label);
            c.text(&mut self.fonts, bold, 12.5 * s, (r.0 + r.2 - lw) / 2.0, (r.1 + r.3) / 2.0 + 12.5 * s * 0.36, label, if done { Color::WHITE } else { TEXT }, 0.0);
        }
    }

    /// Draw the lists that are open, over everything else.
    pub(super) fn pops_draw(&mut self) {
        let s = self.scale;
        let (font, bold, size_px) = (self.ui_font, self.ui_bold, 13.0 * s);
        let spot = self.drop_spot().map(|s| s.mark);
        for level in 0..self.places.pops.len() {
            let shown = self.pop_rows(level);
            let p = &self.places.pops[level];
            let (x0, y0, x1, y1) = (p.x0, p.y0, p.x1, p.y1);
            let c = &mut self.canvas;
            for k in 0..5 {
                let k = k as f32 * s;
                c.fill_rect(x0 - k, y0 - k + 3.0 * s, x1 + k, y1 + k + 3.0 * s, Color { r: 0, g: 0, b: 0, a: 9 });
            }
            rrect(c, x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0, 8.0 * s, FAINT);
            rrect(c, x0, y0, x1, y1, 7.0 * s, Color::WHITE);
            for &(i, top, bottom) in &shown {
                let row = &p.rows[i];
                if row.does == Does::Rule {
                    let y = ((top + bottom) / 2.0).round();
                    c.fill_rect(x0 + 10.0 * s, y, x1 - 10.0 * s, y + s.max(1.0), RULE);
                    continue;
                }
                if spot.map_or(p.at == Some(i), |m| m == Mark::Row(level, i)) {
                    rrect(c, x0 + 5.0 * s, top + 1.0 * s, x1 - 5.0 * s, bottom - 1.0 * s, 5.0 * s, EMBER_TINT);
                }
                let (mid, mut x) = ((top + bottom) / 2.0, x0 + (14.0 + row.indent) * s);
                match &row.icon {
                    Icon::Site(url) => site_icon(c, &mut self.fonts, bold, url, x, mid - 8.0 * s, s),
                    Icon::Folder => folder_icon(c, x, mid - 8.0 * s, s),
                    Icon::Script => script_icon(c, &mut self.fonts, bold, x, mid - 8.0 * s, s),
                    Icon::None => {}
                }
                if row.icon != Icon::None {
                    x += 24.0 * s;
                }
                let folder = matches!(row.does, Does::Folder(_));
                let old = c.set_clip(x0, top, x1 - if folder { 24.0 } else { 10.0 } * s, bottom);
                c.text(&mut self.fonts, font, size_px, x, mid + size_px * 0.36, &row.label, if row.chosen() { TEXT } else { FAINT }, 0.0);
                c.restore_clip(old);
                if folder {
                    let cx = x1 - 16.0 * s;
                    line(c, (cx - 2.0 * s, mid - 4.0 * s), (cx + 2.0 * s, mid), 1.5 * s, MUTED);
                    line(c, (cx + 2.0 * s, mid), (cx - 2.0 * s, mid + 4.0 * s), 1.5 * s, MUTED);
                }
            }
            if let Some(Mark::Line(_, y)) = spot.filter(|m| matches!(m, Mark::Line(l, _) if *l == level)) {
                c.fill_rect(x0 + 6.0 * s, y - 1.0 * s, x1 - 6.0 * s, y + 1.0 * s, EMBER);
            }
            // More above or below than shows: a mark at that edge.
            let more_below = shown.last().is_some_and(|r| r.0 + 1 < p.rows.len());
            if p.first > 0 {
                c.fill_poly(&[((x0 + x1) / 2.0 - 5.0 * s, y0 + 5.0 * s), ((x0 + x1) / 2.0 + 5.0 * s, y0 + 5.0 * s), ((x0 + x1) / 2.0, y0 + 1.0 * s)], MUTED);
            }
            if more_below {
                c.fill_poly(&[((x0 + x1) / 2.0 - 5.0 * s, y1 - 5.0 * s), ((x0 + x1) / 2.0 + 5.0 * s, y1 - 5.0 * s), ((x0 + x1) / 2.0, y1 - 1.0 * s)], MUTED);
            }
        }
        // What is being dragged goes along with the pointer.
        let (x, y) = self.cursor;
        let held = self.places.press.as_ref().filter(|p| p.dragging && (p.by != By::Link || spot.is_some())).map(|p| match &p.what {
            Held::Mark(n) => n.label().to_string(),
            Held::Page(_, title) => title.clone(),
        });
        if let Some(label) = held {
            let label = fitted(&mut self.fonts, font, 12.0 * s, &label, 200.0 * s);
            let w = self.fonts.measure(font, 12.0 * s, &label);
            let (x, y) = (x + 14.0 * s, y + 12.0 * s);
            rrect(&mut self.canvas, x, y, x + w + 18.0 * s, y + 22.0 * s, 6.0 * s, INK);
            self.canvas.text(&mut self.fonts, font, 12.0 * s, x + 9.0 * s, y + 15.5 * s, &label, Color::WHITE, 0.0);
        }
    }
}

/// The windows closed lately that can be opened again: when each was closed, how many tabs it
/// had, and what its tab on show was called.
fn closed_windows() -> Vec<(i64, usize, String)> {
    if places::private() {
        return Vec::new();
    }
    #[cfg(test)]
    let dir = Some(places::test_dir());
    #[cfg(not(test))]
    let dir = crate::ext::profile_dir();
    let Some(text) = dir.and_then(|d| std::fs::read_to_string(d.join("closed.json")).ok()) else { return Vec::new() };
    let all: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap_or_default();
    all.iter()
        .filter_map(|w| {
            let tabs = w["tabs"].as_array()?;
            let shown = &tabs.get(w["active"].as_u64().unwrap_or(0) as usize).or(tabs.first())?;
            let title = shown["title"].as_str().filter(|t| !t.is_empty()).or_else(|| shown["urls"].as_array()?.last()?.as_str()).unwrap_or("").to_string();
            Some((w["at"].as_i64()?, tabs.len(), title))
        })
        .collect()
}
