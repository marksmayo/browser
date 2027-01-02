//! The window's menus: what they hold, when an entry can be chosen, and where everything sits.
//!
//! Nothing here draws or knows of the window: the window asks where the titles and rows are,
//! draws them, and carries out the entry that was chosen. The keys named beside the entries are
//! the same ones the window answers to, and both end in the same place (`shell::App::run`).

use crate::interact::Edit;

/// Something a menu entry, or the key named beside it, does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    NewTab,
    NewWindow,
    NewPrivate,
    OpenFile,
    /// Have the page print itself: a PDF can.
    Print,
    CloseTab,
    Quit,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Reload,
    /// Stop the load that is under way.
    Stop,
    Reader,
    /// Open or close the developer tools.
    DevTools,
    Back,
    Forward,
    History,
    ClearHistory,
    Mark,
    Bookmarks,
    /// Show the bookmarks bar under the toolbar, or put it away.
    MarksBar,
    /// Bookmark every tab's page, in a new folder.
    MarkAll,
    /// Open the tab closed last again.
    Reopen,
    /// Bring bookmarks in from a file or another browser, or write them out.
    Port,
    /// These open a list beside the menu: what was closed lately, where the user was lately, and the bookmarks.
    Closed,
    Recent,
    MarksIn,
    MarksOther,
    /// Whether the browser starts with the tabs it was closed with.
    Continue,
    Help,
    About,
    /// Keep the site on show as an app.
    Keep,
    Apps,
    Extensions,
    Settings,
    /// Only in the menu of an app's window.
    CopyAddress,
    InBrowser,
    RemoveApp,
    /// Only in the menu of a place on the page: the link there.
    OpenLink,
    OpenLinkWindow,
    OpenLinkPrivate,
    /// Fetch what it points at into a file.
    SaveLink,
    CopyLink,
    /// The same of the picture there.
    OpenPicture,
    SavePicture,
    CopyPicture,
    CopyPictureAddress,
    /// Search for what is selected there.
    LookUp,
    SavePage,
    /// The same of the frame that the place is in.
    OpenFrame,
    ReloadFrame,
    /// Show what is there in the developer tools.
    Inspect,
    /// Have one of the words that may have been meant in place of a wrong one; or there are none.
    Respell(u8),
    NoWords,
    /// Take a word for right from now on.
    Learn,
}

/// A word that an entry is called by.
#[derive(Clone, Copy, PartialEq)]
pub struct Word([u8; Word::MOST], u8);

impl Word {
    pub const MOST: usize = 60;
    /// A word that is too long is none.
    pub fn new(word: &str) -> Word {
        let mut w = Word::default();
        if let Some(room) = w.0.get_mut(..word.len()) {
            room.copy_from_slice(word.as_bytes());
            w.1 = word.len() as u8;
        }
        w
    }
    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.0[..self.1 as usize]).unwrap_or("")
    }
}

impl Default for Word {
    fn default() -> Word {
        Word([0; Word::MOST], 0)
    }
}

impl std::fmt::Debug for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.text().fmt(f)
    }
}

/// What the entries depend on: the tab on show and whatever has the focus.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct State {
    pub back: bool,
    pub forward: bool,
    /// A page with an address of its own is shown (not the start page).
    pub page: bool,
    pub cut: bool,
    pub copy: bool,
    pub paste: bool,
    pub marked: bool,
    pub reader: bool,
    pub zoom: f32,
    pub link: bool,
    /// The link there goes to something that can be opened and saved.
    pub goes: bool,
    pub picture: bool,
    /// The picture there was drawn by a script, and has no address.
    pub drawn: bool,
    /// There is something selected to search for.
    pub sought: bool,
    /// The place is in a frame, and that has an address of its own.
    pub framed: bool,
    pub frame: bool,
    /// The document of the page can be saved.
    pub keeps: bool,
    /// The bookmarks bar is shown.
    pub bar: bool,
    /// The site on show can be kept as an app.
    pub app: bool,
    /// The page on show can print itself.
    pub prints: bool,
    /// The browser starts with the tabs it was closed with.
    pub continues: bool,
    /// The word there is not in the dictionary, and these may have been meant.
    pub slip: bool,
    pub words: [Word; crate::spell::BEST],
    /// The page is being loaded, or waits for more that belongs to it.
    pub busy: bool,
}

impl Default for State {
    fn default() -> State {
        State { back: false, forward: false, page: false, cut: false, copy: false, paste: false, marked: false, reader: false, zoom: 1.0, link: false, goes: false, picture: false, drawn: false, sought: false, framed: false, frame: false, keeps: false, bar: false, app: false, prints: false, continues: false, slip: false, words: Default::default(), busy: false }
    }
}

/// The sizes a page can be shown at.
pub const ZOOMS: [f32; 15] = [0.3, 0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

/// The size one step up (`by` > 0) or down from `zoom`, or the page's own size (0).
pub fn zoomed(zoom: f32, by: i32) -> f32 {
    if by == 0 {
        return 1.0;
    }
    let at = ZOOMS.iter().position(|z| *z >= zoom - 0.01).unwrap_or(ZOOMS.len() - 1) as i32;
    ZOOMS[(at + by).clamp(0, ZOOMS.len() as i32 - 1) as usize]
}

impl Act {
    pub fn label(self, st: &State) -> &str {
        match self {
            Act::Respell(i) => st.words.get(i as usize).map_or("", Word::text),
            Act::NoWords => "No suggestions",
            Act::Learn => "Add to dictionary",
            Act::NewTab => "New tab",
            Act::NewWindow => "New window",
            Act::NewPrivate => "New private window",
            Act::OpenFile => "Open file\u{2026}",
            Act::Print => "Print\u{2026}",
            Act::CloseTab => "Close tab",
            Act::Quit => "Quit",
            Act::Cut => "Cut",
            Act::Copy => "Copy",
            Act::Paste => "Paste",
            Act::SelectAll => "Select all",
            Act::Find => "Find in page\u{2026}",
            Act::ZoomIn => "Zoom in",
            Act::ZoomOut => "Zoom out",
            Act::ZoomReset => "Actual size",
            Act::Reload => "Reload",
            Act::Stop => "Stop",
            Act::Reader if st.reader => "Leave reader view",
            Act::Reader => "Reader view",
            Act::DevTools => "Developer tools",
            Act::Back => "Back",
            Act::Forward => "Forward",
            Act::History => "Show history",
            Act::ClearHistory => "Clear browsing data\u{2026}",
            Act::Mark if st.marked => "Edit this bookmark\u{2026}",
            Act::Mark => "Bookmark this page\u{2026}",
            Act::Bookmarks => "Show bookmarks",
            Act::MarksBar if st.bar => "Hide bookmarks bar",
            Act::MarksBar => "Show bookmarks bar",
            Act::MarkAll => "Bookmark all tabs\u{2026}",
            Act::Reopen => "Reopen closed tab",
            Act::Port => "Import and export\u{2026}",
            Act::Closed => "Recently closed",
            Act::Recent => "Recently visited",
            Act::MarksIn => "Bookmarks bar",
            Act::MarksOther => "Other bookmarks",
            Act::Continue if st.continues => "Start with a new tab",
            Act::Continue => "Start where you left off",
            Act::Help => "Help and keyboard shortcuts",
            Act::About => "About Swish",
            Act::Keep => "Install this site as an app\u{2026}",
            Act::Apps => "Apps",
            Act::Extensions => "Extensions",
            Act::Settings => "Settings",
            Act::CopyAddress => "Copy address",
            Act::InBrowser => "Open in the browser",
            Act::RemoveApp => "Remove this app",
            Act::OpenLink => "Open link in new tab",
            Act::OpenLinkWindow => "Open link in new window",
            Act::OpenLinkPrivate => "Open link in private window",
            Act::SaveLink => "Save link as\u{2026}",
            Act::CopyLink => "Copy link address",
            Act::OpenPicture => "Open image in new tab",
            Act::SavePicture => "Save image as\u{2026}",
            Act::CopyPicture => "Copy image",
            Act::CopyPictureAddress => "Copy image address",
            Act::LookUp => "Search the web for this",
            Act::SavePage => "Save page as\u{2026}",
            Act::OpenFrame => "Open frame in new tab",
            Act::ReloadFrame => "Reload frame",
            Act::Inspect => "Inspect",
        }
    }

    /// The key that does the same, as shown beside the entry.
    pub fn keys(self) -> &'static str {
        match self {
            Act::NewTab => "Ctrl+T",
            Act::NewWindow => "Ctrl+N",
            Act::NewPrivate => "Ctrl+Shift+N",
            Act::OpenFile => "Ctrl+O",
            Act::Print => "Ctrl+P",
            Act::CloseTab => "Ctrl+W",
            Act::Quit => "Ctrl+Q",
            Act::Cut => "Ctrl+X",
            Act::Copy => "Ctrl+C",
            Act::Paste => "Ctrl+V",
            Act::SelectAll => "Ctrl+A",
            Act::Find => "Ctrl+F",
            Act::ZoomIn => "Ctrl++",
            Act::ZoomOut => "Ctrl+-",
            Act::ZoomReset => "Ctrl+0",
            Act::Reload => "F5",
            Act::Stop => "Esc",
            Act::Reader => "F9",
            Act::DevTools => "F12",
            Act::Back => "Alt+Left",
            Act::Forward => "Alt+Right",
            Act::History => "Ctrl+H",
            Act::ClearHistory => "Ctrl+Shift+Del",
            Act::Mark => "Ctrl+D",
            Act::Bookmarks => "Ctrl+Shift+O",
            Act::MarksBar => "Ctrl+Shift+B",
            Act::MarkAll => "Ctrl+Shift+D",
            Act::Reopen => "Ctrl+Shift+T",
            Act::Help => "F1",
            Act::Settings => "Ctrl+,",
            // What opens a list says so where the others name their keys.
            Act::Closed | Act::Recent | Act::MarksIn | Act::MarksOther => "\u{203a}",
            Act::Continue | Act::About | Act::OpenLink | Act::OpenLinkWindow | Act::OpenLinkPrivate | Act::SaveLink | Act::CopyLink | Act::OpenPicture | Act::SavePicture | Act::CopyPicture | Act::CopyPictureAddress | Act::Port | Act::Keep | Act::Apps | Act::Extensions | Act::CopyAddress | Act::InBrowser | Act::RemoveApp | Act::LookUp | Act::SavePage | Act::OpenFrame | Act::ReloadFrame | Act::Inspect | Act::Respell(_) | Act::NoWords | Act::Learn => "",
        }
    }

    /// Can the entry be chosen just now? One that cannot is drawn grey.
    pub fn enabled(self, st: &State) -> bool {
        match self {
            Act::Back => st.back,
            Act::Forward => st.forward,
            Act::Cut => st.cut,
            Act::Copy => st.copy,
            Act::Paste => st.paste,
            Act::ZoomIn => st.zoom < ZOOMS[ZOOMS.len() - 1] - 0.01,
            Act::ZoomOut => st.zoom > ZOOMS[0] + 0.01,
            Act::ZoomReset => (st.zoom - crate::settings::zoom()).abs() > 0.001,
            Act::Reader => st.page || st.reader,
            Act::Print => st.prints,
            Act::Stop => st.busy,
            Act::Mark => st.page,
            Act::OpenLink | Act::OpenLinkWindow | Act::OpenLinkPrivate | Act::SaveLink => st.link && st.goes,
            Act::CopyLink => st.link,
            Act::OpenPicture | Act::CopyPictureAddress => st.picture,
            Act::SavePicture | Act::CopyPicture => st.picture || st.drawn,
            Act::LookUp => st.sought,
            Act::SavePage => st.keeps,
            Act::OpenFrame => st.frame,
            Act::Keep => st.app,
            Act::NoWords => false,
            _ => true,
        }
    }

    /// Does the entry open a list beside the menu, rather than do something?
    pub fn sub(self) -> bool {
        matches!(self, Act::Closed | Act::Recent | Act::MarksIn | Act::MarksOther)
    }

    /// The editing command an entry stands for.
    pub fn edit(self) -> Option<Edit> {
        match self {
            Act::Cut => Some(Edit::Cut),
            Act::Copy => Some(Edit::Copy),
            Act::Paste => Some(Edit::Paste),
            Act::SelectAll => Some(Edit::SelectAll),
            _ => None,
        }
    }
}

/// A row of a menu: an entry, or (`None`) a rule between groups of them.
pub type Row = Option<Act>;

pub struct Menu {
    pub title: &'static str,
    /// The letter that opens it with Alt.
    pub letter: char,
    pub rows: &'static [Row],
}

/// The menus of the bar, left to right.
pub static BAR: [Menu; 6] = [
    Menu { title: "File", letter: 'f', rows: &[Some(Act::NewTab), Some(Act::NewWindow), Some(Act::NewPrivate), None, Some(Act::OpenFile), Some(Act::Print), None, Some(Act::Keep), Some(Act::Apps), Some(Act::Extensions), Some(Act::Settings), None, Some(Act::CloseTab), Some(Act::Quit)] },
    Menu { title: "Edit", letter: 'e', rows: &[Some(Act::Cut), Some(Act::Copy), Some(Act::Paste), None, Some(Act::SelectAll), None, Some(Act::Find)] },
    Menu { title: "View", letter: 'v', rows: &[Some(Act::ZoomIn), Some(Act::ZoomOut), Some(Act::ZoomReset), None, Some(Act::Reload), Some(Act::Stop), Some(Act::Reader), None, Some(Act::MarksBar), None, Some(Act::DevTools)] },
    Menu { title: "History", letter: 's', rows: &[Some(Act::Back), Some(Act::Forward), None, Some(Act::History), Some(Act::ClearHistory), None, Some(Act::Reopen), Some(Act::Closed), Some(Act::Recent), None, Some(Act::Continue)] },
    Menu { title: "Bookmarks", letter: 'b', rows: &[Some(Act::Mark), Some(Act::MarkAll), None, Some(Act::Bookmarks), Some(Act::Port), None, Some(Act::MarksIn), Some(Act::MarksOther)] },
    Menu { title: "Help", letter: 'h', rows: &[Some(Act::Help), Some(Act::About)] },
];

/// The menu a letter pressed with Alt opens.
pub fn lettered(key: &str) -> Option<usize> {
    let mut cs = key.chars();
    let c = cs.next().filter(|_| cs.next().is_none())?.to_ascii_lowercase();
    BAR.iter().position(|m| m.letter == c)
}

/// The menu for a place on the page: what can be done with the link, the picture, the field or the
/// selected text there, or with the page and its frame where there is none of these.
pub fn context(st: &State, field: bool) -> Vec<Row> {
    let mut groups: Vec<Vec<Act>> = Vec::new();
    if field && st.slip {
        let words: Vec<Act> = (0..st.words.len() as u8).filter(|&i| !st.words[i as usize].text().is_empty()).map(Act::Respell).collect();
        groups.push(if words.is_empty() { vec![Act::NoWords] } else { words });
        groups.push(vec![Act::Learn]);
    }
    if st.link {
        groups.push(vec![Act::OpenLink, Act::OpenLinkWindow, Act::OpenLinkPrivate]);
        groups.push(vec![Act::SaveLink, Act::CopyLink]);
    }
    if st.picture {
        groups.push(vec![Act::OpenPicture, Act::SavePicture, Act::CopyPicture, Act::CopyPictureAddress]);
    } else if st.drawn {
        groups.push(vec![Act::SavePicture, Act::CopyPicture]);
    }
    if field {
        groups.push(vec![Act::Cut, Act::Copy, Act::Paste, Act::SelectAll]);
    } else if st.copy {
        groups.push(vec![Act::Copy, Act::SelectAll]);
    }
    if st.copy && st.sought {
        groups.push(vec![Act::LookUp]);
    }
    if groups.is_empty() {
        groups.push(vec![Act::Back, Act::Forward, Act::Reload]);
        groups.push(if st.prints { vec![Act::SavePage, Act::Print] } else { vec![Act::SavePage] });
        groups.push(vec![Act::SelectAll]);
        if st.framed {
            groups.push(vec![Act::OpenFrame, Act::ReloadFrame]);
        }
    }
    groups.push(vec![Act::Inspect]);
    let mut rows = Vec::new();
    for g in groups {
        if !rows.is_empty() {
            rows.push(None);
        }
        rows.extend(g.into_iter().map(Some));
    }
    rows
}

/// The menu for a line of text in the window's own chrome: the address, or what is looked for.
pub fn line_context() -> Vec<Row> {
    vec![Some(Act::Cut), Some(Act::Copy), Some(Act::Paste), None, Some(Act::SelectAll)]
}

/// The row to move to from `at` with the arrow keys: the next entry that can be chosen, round
/// and round. `None` if there is none at all.
pub fn step(rows: &[Row], st: &State, at: Option<usize>, back: bool) -> Option<usize> {
    let n = rows.len();
    let able = |i: &usize| rows[*i].is_some_and(|a| a.enabled(st));
    match (at, back) {
        (Some(a), false) => (1..=n).map(|k| (a + k) % n).find(able),
        (Some(a), true) => (1..=n).map(|k| (a + n - k % n) % n).find(able),
        (None, false) => (0..n).find(able),
        (None, true) => (0..n).rev().find(able),
    }
}

/// The entries that begin with a letter and can be chosen, for typing a letter in an open menu.
pub fn beginning(rows: &[Row], st: &State, key: &str) -> Vec<usize> {
    let mut cs = key.chars();
    let Some(c) = cs.next().filter(|c| cs.next().is_none() && c.is_alphanumeric()) else { return Vec::new() };
    (0..rows.len()).filter(|&i| rows[i].is_some_and(|a| a.enabled(st) && a.label(st).chars().next().is_some_and(|l| l.eq_ignore_ascii_case(&c)))).collect()
}

// Metrics, in logical pixels.
pub const BAR_H: f32 = 26.0;
const TITLE_PAD: f32 = 9.0;
const BAR_LEFT: f32 = 6.0;
const ROW_H: f32 = 28.0;
const RULE_H: f32 = 9.0;
const PAD: f32 = 5.0;
const SIDE: f32 = 14.0;
const GAP: f32 = 36.0;
const MIN_W: f32 = 190.0;

/// Where each title of the bar begins and ends, given how wide its text is at the display's scale `s`.
pub fn titles(s: f32, mut measure: impl FnMut(&str) -> f32) -> Vec<(f32, f32)> {
    let mut x = BAR_LEFT * s;
    BAR.iter()
        .map(|m| {
            let w = measure(m.title) + 2.0 * TITLE_PAD * s;
            x += w;
            (x - w, x)
        })
        .collect()
}

/// The title of the bar at `x`.
pub fn title_at(titles: &[(f32, f32)], x: f32) -> Option<usize> {
    titles.iter().position(|t| x >= t.0 && x < t.1)
}

/// An open menu's place in the window.
#[derive(Clone, PartialEq, Debug)]
pub struct Panel {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// Top and bottom of each row.
    pub rows: Vec<(f32, f32)>,
}

impl Panel {
    /// Lay a menu out with its corner at (`x`, `y`), moved as much as it takes to fit in a window `bounds` wide and high.
    pub fn new(rows: &[Row], st: &State, at: (f32, f32), bounds: (f32, f32), s: f32, mut measure: impl FnMut(&str) -> f32) -> Panel {
        let (mut label, mut keys) = (0.0f32, 0.0f32);
        for a in rows.iter().flatten() {
            label = label.max(measure(a.label(st)));
            keys = keys.max(measure(a.keys()));
        }
        let w = (label + keys + (2.0 * SIDE + if keys > 0.0 { GAP } else { 0.0 }) * s).max(MIN_W * s);
        let h = rows.iter().map(|r| if r.is_some() { ROW_H } else { RULE_H }).sum::<f32>() * s + 2.0 * PAD * s;
        let x0 = at.0.min(bounds.0 - w - 2.0 * s).max(0.0).round();
        let y0 = if at.1 + h > bounds.1 { (bounds.1 - h - 2.0 * s).max(0.0) } else { at.1 }.round();
        let mut y = y0 + PAD * s;
        let rows = rows
            .iter()
            .map(|r| {
                let top = y;
                y += if r.is_some() { ROW_H } else { RULE_H } * s;
                (top, y)
            })
            .collect();
        Panel { x0, y0, x1: x0 + w, y1: y0 + h, rows }
    }

    pub fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    /// The row at a point.
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        if x < self.x0 || x >= self.x1 {
            return None;
        }
        self.rows.iter().position(|r| y >= r.0 && y < r.1)
    }
}

/// Cut, copy, paste or select all in a line of the window's own: the address, or what is looked
/// for. Such a line is selected whole or not at all, and typing goes on at its end.
pub fn edit_line(text: &mut String, selected: &mut bool, what: Edit, clip: &mut String) {
    match what {
        Edit::SelectAll => *selected = !text.is_empty(),
        Edit::Copy | Edit::Cut => {
            if !text.is_empty() {
                crate::interact::copy(clip, text);
                if what == Edit::Cut {
                    text.clear();
                    *selected = false;
                }
            }
        }
        Edit::Paste => {
            let got: String = crate::interact::paste(clip).chars().filter(|c| !c.is_control()).collect();
            if got.is_empty() {
                return;
            }
            if *selected {
                text.clear();
            }
            *selected = false;
            text.push_str(got.trim());
        }
    }
}
