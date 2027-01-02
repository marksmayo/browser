//! Sites kept as apps, in the window: asking the user whether to keep one, and the window of an
//! app, which has a bar of its own in place of the menus, tabs and address.

use super::*;
use crate::apps;

/// How high the bar of an app is, in logical pixels.
const BAR: f32 = 34.0;
/// How long a question is on show before it can be said yes to: what the user was in the middle
/// of pressing is not an answer.
const SOON: std::time::Duration = std::time::Duration::from_millis(500);

/// What the user is asked.
#[derive(Clone)]
enum About {
    /// Is a site to be kept as an app?
    Keep(Rc<apps::Offer>),
    /// May the page of this origin read the clipboard?
    Clip(String),
    /// May the page at this address use the microphone?
    Microphone(Url),
    /// Is the window to close while so many files are on their way?
    Leave(usize),
    /// May a page have all that is in a folder?
    Folder(super::chooser::Folder),
}

/// The user is being asked something about the page on show.
pub(super) struct Asking {
    about: About,
    /// The page asked for it, and waits for the answer.
    since: std::time::Instant,
    /// Which button is in hand: yes, or no.
    at: Option<bool>,
}

/// How high the rows above the page are, in logical pixels.
pub(super) fn chrome_h(app: bool) -> f32 {
    if app { BAR } else { menu::BAR_H + TABS_H + TOOL_H }
}

/// The sign that the microphone is on: a white one on a red disc.
pub(super) fn ear(c: &mut Canvas, x: f32, y: f32, s: f32) {
    c.fill_circle(x, y, 9.0 * s, Color::rgb(208, 32, 32));
    rrect(c, x - 1.9 * s, y - 5.6 * s, x + 1.9 * s, y + 1.2 * s, 1.9 * s, Color::WHITE);
    arc(c, x, y - 0.6 * s, 3.6 * s, 0.0, 180.0, 1.1 * s, Color::WHITE);
    line(c, (x, y + 3.0 * s), (x, y + 5.0 * s), 1.1 * s, Color::WHITE);
}

/// Is a colour a dark one, on which white can be read?
fn dark(c: Color) -> bool {
    c.r as u32 * 299 + c.g as u32 * 587 + c.b as u32 * 114 < 140_000
}

impl App {
    /// Start another of these programs.
    fn launch(&mut self, arg: &str) {
        #[cfg(test)]
        self.launched.push(arg.to_string());
        if self.live {
            apps::launch(arg);
        }
    }

    /// The browser is to open this address.
    pub(super) fn in_browser(&mut self, url: &Url) {
        if matches!(url.scheme(), "http" | "https") {
            self.launch(url.as_str());
        }
    }

    /// In an app's window: a page that wants to go to an address outside the app has the browser
    /// go there. Answers whether that is so.
    pub(super) fn leaves(&mut self, url: &Url) -> bool {
        let Some(app) = &self.app else { return false };
        // From one page to the next elsewhere (signing in, say) the way back must not be lost.
        let away = self.tabs[self.active].url.as_ref().is_some_and(|u| !crate::manifest::within(u, &app.scope));
        if away || crate::manifest::within(url, &app.scope) {
            return false;
        }
        self.in_browser(url);
        true
    }

    /// What the menus do, as far as an app's window is concerned. `None` leaves it to the browser's.
    pub(super) fn app_run(&mut self, act: Act) -> Option<bool> {
        let app = self.app.clone();
        match act {
            Act::Keep => self.ask_to_keep(),
            Act::Apps if app.is_none() => self.open("about:apps"),
            Act::InBrowser => {
                if let Some(u) = self.tab().url.clone() {
                    self.in_browser(&u);
                }
            }
            Act::RemoveApp => {
                if let (Some(app), Some(home)) = (app, apps::home()) {
                    return Some(apps::remove(&home, &app.key));
                }
            }
            Act::CopyAddress => {
                if let Some(u) = self.tab().url.clone() {
                    crate::interact::copy(&mut self.clip, u.as_str());
                }
            }
            Act::OpenLink if app.is_some() => {
                if let Some(url) = self.spot.link.take() {
                    self.in_browser(&url);
                }
            }
            // An app has one page, and what is the browser's is seen to there.
            Act::NewTab | Act::NewWindow | Act::NewPrivate | Act::OpenFile | Act::Mark | Act::Bookmarks | Act::History | Act::ClearHistory | Act::Help | Act::About | Act::Apps | Act::Extensions | Act::Settings | Act::MarksBar | Act::MarkAll | Act::Reopen | Act::Port if app.is_some() => {}
            _ => return None,
        }
        self.redraw();
        Some(false)
    }

    // ------------------------------------------------------------ asking

    /// Ask the user whether the page on show is to be kept as an app.
    pub(super) fn ask_to_keep(&mut self) {
        let Some(offer) = self.tabs[self.active].offer.clone() else { return };
        self.close_menu();
        self.asking = Some(Asking { about: About::Keep(offer), since: std::time::Instant::now(), at: None });
        self.redraw();
    }

    /// A page that would listen to the microphone has to wait until its tab is on show, and
    /// until nothing else is being asked.
    fn ask_to_listen(&mut self) {
        if self.asking.is_none() && let Some(url) = self.tabs[self.active].would_listen.take() {
            self.close_menu();
            self.asking = Some(Asking { about: About::Microphone(url), since: std::time::Instant::now(), at: None });
        }
    }

    /// The window is to close, and files are on their way.
    pub(super) fn ask_to_leave(&mut self, n: usize) {
        // Whatever a page waits to hear is no.
        self.answer(false);
        self.close_menu();
        self.asking = Some(Asking { about: About::Leave(n), since: std::time::Instant::now(), at: None });
        self.redraw();
    }

    /// The page of a tab would have the user asked.
    pub(super) fn page_asks(&mut self, i: usize) {
        if i == self.active && self.asking.is_none() && self.tabs[i].offer.is_some() && self.app.is_none() {
            self.ask_to_keep();
        } else {
            self.tabs[i].remote.send(Cmd::Kept(false));
        }
    }

    /// The page of a tab would read the clipboard: only what is on show may ask.
    pub(super) fn page_asks_clip(&mut self, i: usize, from: String) {
        if i == self.active && self.asking.is_none() {
            self.close_menu();
            self.asking = Some(Asking { about: About::Clip(from), since: std::time::Instant::now(), at: None });
            self.redraw();
        } else {
            self.tabs[i].remote.send(Cmd::MayRead { from, yes: false });
        }
    }

    /// A page would have a whole folder.
    pub(super) fn ask_folder(&mut self, folder: super::chooser::Folder) {
        self.close_menu();
        self.asking = Some(Asking { about: About::Folder(folder), since: std::time::Instant::now(), at: None });
        self.redraw();
    }

    /// The user said yes or no, or the page is gone that this was about.
    pub(super) fn answer(&mut self, yes: bool) {
        let Some(asking) = self.asking.take() else { return };
        self.redraw();
        let offer = match asking.about {
            About::Keep(offer) => offer,
            About::Clip(from) => return self.tabs[self.active].remote.send(Cmd::MayRead { from, yes }),
            About::Microphone(url) => return self.tabs[self.active].remote.send(Cmd::Microphone(url, yes)),
            About::Leave(_) => return self.aside.leave = yes,
            About::Folder(f) => return f.answer(yes),
        };
        let mut done = false;
        if let (true, Some(home), Ok(exe)) = (yes, self.app_home(), std::env::current_exe()) {
            match apps::keep(&home, apps::menu().as_deref(), &exe, &offer) {
                Ok(app) => {
                    done = true;
                    self.tabs[self.active].offer = None;
                    self.launch(&format!("--app={}", app.start));
                }
                Err(e) => self.notice = Some((format!("Not kept: {e}"), std::time::Instant::now())),
            }
        }
        self.tabs[self.active].remote.send(Cmd::Kept(done));
    }

    fn app_home(&self) -> Option<std::path::PathBuf> {
        #[cfg(test)]
        return self.home.clone();
        #[cfg(not(test))]
        apps::home()
    }

    /// Where the question is, and its buttons: yes, then no.
    fn ask_places(&self) -> [(f32, f32, f32, f32); 3] {
        let s = self.scale;
        let w = (380.0 * s).min(self.canvas.w as f32 - 16.0 * s);
        let x1 = self.canvas.w as f32 - 14.0 * s;
        let y0 = self.chrome() + 8.0 * s;
        let (b, bw) = (y0 + 126.0 * s, 92.0 * s);
        let yes = (x1 - 16.0 * s - bw, b, x1 - 16.0 * s, b + 32.0 * s);
        [(x1 - w, y0, x1, y0 + 174.0 * s), yes, (yes.0 - 10.0 * s - bw, b, yes.0 - 10.0 * s, b + 32.0 * s)]
    }

    /// While the user is being asked, nothing else is: whatever is pressed is about the question.
    /// Answers whether this was.
    pub(super) fn ask_event(&mut self, event: &WindowEvent) -> bool {
        if self.asking.is_none() {
            return false;
        }
        let [panel, yes, no] = self.ask_places();
        let on = |r: (f32, f32, f32, f32), p: (f32, f32)| p.0 >= r.0 && p.0 < r.2 && p.1 >= r.1 && p.1 < r.3;
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                let at = if on(yes, self.cursor) { Some(true) } else if on(no, self.cursor) { Some(false) } else { None };
                if let Some(a) = self.asking.as_mut().filter(|a| a.at != at) {
                    a.at = at;
                    self.redraw();
                }
                true
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => {
                let (p, old) = (self.cursor, self.asking.as_ref().is_some_and(|a| a.since.elapsed() >= SOON));
                if on(yes, p) {
                    if old {
                        self.answer(true);
                    }
                } else if on(no, p) || !on(panel, p) {
                    self.answer(false);
                }
                true
            }
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => true,
            _ => false,
        }
    }

    /// The same of a key.
    pub(super) fn ask_key(&mut self, key: &Key, pressed: bool, repeat: bool) -> bool {
        let Some(a) = &mut self.asking else { return false };
        if pressed && !repeat {
            match key {
                Key::Named(NamedKey::Escape) => self.answer(false),
                Key::Named(NamedKey::Tab | NamedKey::ArrowLeft | NamedKey::ArrowRight) => {
                    a.at = Some(!a.at.unwrap_or(false));
                    self.redraw();
                }
                Key::Named(NamedKey::Enter) => {
                    // Only a button that was gone to is pressed.
                    if let (Some(yes), true) = (a.at, a.since.elapsed() >= SOON) {
                        self.answer(yes);
                    }
                }
                _ => {}
            }
        }
        true
    }

    fn ask_draw(&mut self) {
        let Some(a) = &self.asking else { return };
        let (about, at) = (a.about.clone(), a.at);
        let s = self.scale;
        let [p, yes, no] = self.ask_places();
        let (font, bold) = (self.ui_font, self.ui_bold);
        let c = &mut self.canvas;
        for k in 0..6 {
            let k = k as f32 * s;
            c.fill_rect(p.0 - k, p.1 - k + 3.0 * s, p.2 + k, p.3 + k + 3.0 * s, Color { r: 0, g: 0, b: 0, a: 9 });
        }
        rrect(c, p.0 - 1.0, p.1 - 1.0, p.2 + 1.0, p.3 + 1.0, 10.0 * s, FAINT);
        rrect(c, p.0, p.1, p.2, p.3, 9.0 * s, Color::WHITE);
        let x = p.0 + 16.0 * s;
        let (title, labels) = match &about {
            About::Keep(_) => ("Keep this site as an app?", ["Install", "Cancel"]),
            About::Clip(_) => ("Let this site read the clipboard?", ["Allow", "Block"]),
            About::Microphone(_) => ("Let this site use the microphone?", ["Allow", "Block"]),
            About::Leave(_) => ("Close while files are coming?", ["Close", "Stay"]),
            About::Folder(_) => ("Give this site a whole folder?", ["Give", "Cancel"]),
        };
        c.text(&mut self.fonts, bold, 15.0 * s, x, p.1 + 29.0 * s, title, TEXT, 0.0);
        match &about {
            About::Keep(offer) => {
                c.image(&offer.icon, x, p.1 + 46.0 * s, 48.0 * s, 48.0 * s);
                let old = c.set_clip(p.0, p.1, p.2 - 12.0 * s, p.3);
                let tx = x + 62.0 * s;
                c.text(&mut self.fonts, bold, 13.5 * s, tx, p.1 + 65.0 * s, offer.manifest.title(), TEXT, 0.0);
                // Who it is from is what the address says, not what the site does.
                let from = offer.manifest.start.origin().ascii_serialization();
                c.text(&mut self.fonts, font, 12.5 * s, tx, p.1 + 85.0 * s, &from, MUTED, 0.0);
                c.restore_clip(old);
                c.text(&mut self.fonts, font, 12.0 * s, x, p.1 + 114.0 * s, "It gets a window of its own and a place in the menu.", MUTED, 0.0);
            }
            // Who it is from is what the address says, not what the site does.
            About::Clip(from) => {
                let old = c.set_clip(p.0, p.1, p.2 - 12.0 * s, p.3);
                c.text(&mut self.fonts, bold, 13.5 * s, x, p.1 + 62.0 * s, from, TEXT, 0.0);
                c.text(&mut self.fonts, font, 12.5 * s, x, p.1 + 86.0 * s, "It would see whatever you copied last, in any program,", MUTED, 0.0);
                c.text(&mut self.fonts, font, 12.5 * s, x, p.1 + 104.0 * s, "for as long as this page is open.", MUTED, 0.0);
                c.restore_clip(old);
            }
            About::Folder(f) => {
                let old = c.set_clip(p.0, p.1, p.2 - 12.0 * s, p.3);
                c.text(&mut self.fonts, bold, 13.5 * s, x, p.1 + 62.0 * s, &from_where(&f.from), TEXT, 0.0);
                let what = if f.count == 1 { "The one file".to_string() } else { format!("All {} files", f.count) };
                c.text(&mut self.fonts, font, 12.5 * s, x, p.1 + 86.0 * s, &format!("{what} in the folder, and in those within it:"), MUTED, 0.0);
                c.text(&mut self.fonts, bold, 12.5 * s, x, p.1 + 106.0 * s, &f.name, TEXT, 0.0);
                c.restore_clip(old);
            }
            About::Microphone(url) => {
                let old = c.set_clip(p.0, p.1, p.2 - 12.0 * s, p.3);
                c.text(&mut self.fonts, bold, 13.5 * s, x, p.1 + 62.0 * s, &from_where(url), TEXT, 0.0);
                c.text(&mut self.fonts, font, 12.5 * s, x, p.1 + 86.0 * s, "It would hear you until you leave the page.", MUTED, 0.0);
                c.text(&mut self.fonts, font, 12.5 * s, x, p.1 + 104.0 * s, "A red sign shows in its tab while it does.", MUTED, 0.0);
                c.restore_clip(old);
            }
            About::Leave(n) => {
                let head = if *n == 1 { "1 file is on its way.".to_string() } else { format!("{n} files are on their way.") };
                let then = if crate::ext::private() { ["What came of it is thrown away, as this", "window is private."] } else { ["It stops now. You can go on with it later,", "on the page of downloads (Ctrl+J)."] };
                c.text(&mut self.fonts, bold, 13.5 * s, x, p.1 + 62.0 * s, &head, TEXT, 0.0);
                c.text(&mut self.fonts, font, 12.5 * s, x, p.1 + 86.0 * s, then[0], MUTED, 0.0);
                c.text(&mut self.fonts, font, 12.5 * s, x, p.1 + 104.0 * s, then[1], MUTED, 0.0);
            }
        }
        for (r, label, first) in [(yes, labels[0], true), (no, labels[1], false)] {
            let hot = at == Some(first);
            rrect(c, r.0, r.1, r.2, r.3, 7.0 * s, if first { if hot { INK_HOVER } else { INK } } else if hot { PAPER_HOVER } else { FIELD });
            let w = self.fonts.measure(bold, 12.5 * s, label);
            c.text(&mut self.fonts, bold, 12.5 * s, (r.0 + r.2 - w) / 2.0, (r.1 + r.3) / 2.0 + 4.5 * s, label, if first { Color::WHITE } else { TEXT }, 0.0);
        }
    }

    // ------------------------------------------------------------ the address field

    /// The middle of the mark that says a site can be kept as an app.
    fn keep_x(&self) -> Option<f32> {
        let tab = &self.tabs[self.active];
        let (s, end) = (self.scale, self.field().2);
        (tab.offer.is_some() && !self.editing).then(|| end - if (tab.zoom - 1.0).abs() > 0.001 { 104.0 } else { 48.0 } * s)
    }

    pub(super) fn on_keep(&self, x: f32) -> bool {
        self.keep_x().is_some_and(|k| (x - k).abs() < 12.0 * self.scale)
    }

    /// How much of the field's end the mark takes.
    pub(super) fn keep_w(&self) -> f32 {
        if self.keep_x().is_some() { 26.0 * self.scale } else { 0.0 }
    }

    /// An arrow into a tray.
    fn keep_draw(&mut self) {
        let Some(x) = self.keep_x() else { return };
        let (s, f) = (self.scale, self.field());
        let (y, w) = ((f.1 + f.3) / 2.0, 1.6 * s);
        let ink = if self.hover == Hit::Keep { TEXT } else { MUTED };
        let c = &mut self.canvas;
        line(c, (x, y - 7.0 * s), (x, y + 2.0 * s), w, ink);
        line(c, (x - 3.5 * s, y - 1.5 * s), (x, y + 2.0 * s), w, ink);
        line(c, (x + 3.5 * s, y - 1.5 * s), (x, y + 2.0 * s), w, ink);
        line(c, (x - 7.0 * s, y + 2.0 * s), (x - 7.0 * s, y + 6.5 * s), w, ink);
        line(c, (x + 7.0 * s, y + 2.0 * s), (x + 7.0 * s, y + 6.5 * s), w, ink);
        line(c, (x - 7.0 * s, y + 6.5 * s), (x + 7.0 * s, y + 6.5 * s), w, ink);
    }

    /// What of all this lies over the rest of the window.
    pub(super) fn apps_draw(&mut self) {
        self.ask_to_listen();
        if self.app.is_none() {
            self.keep_draw();
        }
        self.ask_draw();
    }

    // ------------------------------------------------------------ the window of an app

    /// What the bar of an app has at `x`: a way back, reading anew if the app asks for that much
    /// of a browser, and at the end its menu and the window's own buttons.
    pub(super) fn app_hit(&self, x: f32) -> Hit {
        let (s, w) = (self.scale, self.canvas.w as f32);
        let end = if OWN_FRAME { w - 3.0 * WIN_W * s } else { w };
        let lesser = self.app.as_ref().is_some_and(|a| a.display == crate::manifest::Display::MinimalUi);
        if x >= end {
            Hit::Win((2.0 - ((w - x) / (WIN_W * s)).floor()).clamp(0.0, 2.0) as u8)
        } else if x >= end - 38.0 * s {
            Hit::AppMenu
        } else if x < 38.0 * s && self.tabs[self.active].hist_pos > 0 {
            Hit::Back
        } else if lesser && (38.0 * s..72.0 * s).contains(&x) {
            Hit::Reload
        } else if OWN_FRAME {
            Hit::Drag
        } else {
            Hit::None
        }
    }

    pub(super) fn open_app_menu(&mut self) {
        let mut rows = vec![Some(Act::Back), Some(Act::Forward), Some(Act::Reload), Some(Act::Stop), None, Some(Act::Find), Some(Act::ZoomIn), Some(Act::ZoomOut), Some(Act::ZoomReset), Some(Act::Print), None, Some(Act::CopyAddress), Some(Act::InBrowser)];
        if self.app.as_ref().is_some_and(|a| apps::home().is_some_and(|h| h.join(&a.key).exists())) {
            rows.push(Some(Act::RemoveApp));
        }
        rows.extend([None, Some(Act::Quit)]);
        let (s, w) = (self.scale, self.canvas.w as f32);
        self.open_at(rows, (w - 260.0 * s, BAR * s), true);
    }

    /// What the window of an app is called: the app, and what its page says it shows.
    pub(super) fn title(&self, page: &str) -> String {
        match &self.app {
            Some(a) if page.is_empty() || page == a.name => a.name.clone(),
            Some(a) if page.contains(&a.name) => page.to_string(),
            Some(a) => format!("{} - {page}", a.name),
            None => window_title(page),
        }
    }

    pub(super) fn app_bar_draw(&mut self) {
        let Some(app) = self.app.clone() else { return };
        let (s, w) = (self.scale, self.canvas.w as f32);
        let h = self.chrome();
        let tab = &self.tabs[self.active];
        // The page may ask for a colour of its own, but only while it is the app's.
        let at = tab.url.clone();
        let home = at.as_ref().is_none_or(|u| crate::manifest::within(u, &app.scope));
        let back = tab.frame.as_ref().and_then(|f| f.theme).filter(|_| home).or(app.theme).unwrap_or(INK);
        let back = Color { a: 255, ..back };
        let ink = if dark(back) { Color::WHITE } else { TEXT };
        let soft = Color { a: 40, ..ink };
        let (can_back, stops, listening, mid) = (tab.hist_pos > 0, tab.busy(), tab.listening, h / 2.0);
        let title = self.title(&tab.title);
        let hover = self.hover;
        let lesser = app.display == crate::manifest::Display::MinimalUi;
        self.canvas.fill_rect(0.0, 0.0, w, h, back);
        let end = if OWN_FRAME { w - 3.0 * WIN_W * s } else { w };
        let c = &mut self.canvas;
        let mut x = 14.0 * s;
        if can_back {
            if hover == Hit::Back {
                c.fill_circle(19.0 * s, mid, 13.0 * s, soft);
            }
            chevron(c, 18.0 * s, mid, s * 0.85, 1.0, ink);
            x = 40.0 * s;
        }
        if lesser {
            if hover == Hit::Reload {
                c.fill_circle(55.0 * s, mid, 13.0 * s, soft);
            }
            if stops {
                cross(c, 55.0 * s, mid, 4.5 * s, 1.6 * s, ink);
            } else {
                arc(c, 55.0 * s, mid, 5.5 * s, -50.0, 230.0, 1.6 * s, ink);
                let (ax, ay) = (55.0 * s + 5.0 * s, mid - 4.0 * s);
                c.fill_poly(&[(ax - 4.0 * s, ay), (ax + 1.5 * s, ay - 4.0 * s), (ax + 1.5 * s, ay + 1.5 * s)], ink);
            }
            x = 76.0 * s;
        }
        if listening {
            ear(c, x + 10.0 * s, mid, s);
            x += 28.0 * s;
        }
        // Away from the app, or with this much of a browser, the bar says where the page is from.
        let from = at.filter(|u| !home || lesser && u.scheme() != "about").map(|u| from_where(&u));
        let old = c.set_clip(x, 0.0, end - 44.0 * s, h);
        let base = mid + 4.6 * s;
        if let Some(from) = from {
            let label = if from.starts_with("https:") { from.trim_start_matches("https://").to_string() } else { from };
            let lw = self.fonts.measure(self.ui_font, 12.0 * s, &label);
            rrect(c, x, mid - 10.0 * s, x + lw + 18.0 * s, mid + 10.0 * s, 10.0 * s, soft);
            c.text(&mut self.fonts, self.ui_font, 12.0 * s, x + 9.0 * s, base - 0.4 * s, &label, ink, 0.0);
            x += lw + 28.0 * s;
        }
        c.text(&mut self.fonts, self.ui_bold, 12.5 * s, x, base, &title, ink, 0.0);
        c.restore_clip(old);
        if hover == Hit::AppMenu {
            c.fill_rect(end - 38.0 * s, 0.0, end, h, soft);
        }
        for k in -1..=1 {
            c.fill_circle(end - 19.0 * s, mid + k as f32 * 4.6 * s, 1.5 * s, ink);
        }
        if OWN_FRAME {
            let full = self.window.as_ref().is_some_and(|w| w.is_maximized());
            for k in 0..3u8 {
                let x0 = w - (3 - k) as f32 * WIN_W * s;
                let on = hover == Hit::Win(k);
                if on {
                    c.fill_rect(x0, 0.0, x0 + WIN_W * s, h, if k == 2 { Color::rgb(214, 48, 49) } else { soft });
                }
                let ink = if on && k == 2 { Color::WHITE } else { ink };
                let (cx, r, t) = ((x0 + WIN_W * s / 2.0).round(), 4.5 * s, s.max(1.0));
                let cy = mid.round();
                match k {
                    0 => c.fill_rect(cx - r, cy, cx + r, cy + t, ink),
                    1 => {
                        let r = if full { r - s } else { r };
                        c.fill_rect(cx - r, cy - r, cx + r, cy - r + t, ink);
                        c.fill_rect(cx - r, cy + r - t, cx + r, cy + r, ink);
                        c.fill_rect(cx - r, cy - r, cx - r + t, cy + r, ink);
                        c.fill_rect(cx + r - t, cy - r, cx + r, cy + r, ink);
                    }
                    _ => cross(c, cx, cy, r, 1.2 * s, ink),
                }
            }
        }
    }
}

/// Where a page is from, as an app's window says it. A file is from no site, and has no name for one.
fn from_where(u: &Url) -> String {
    match u.origin() {
        url::Origin::Tuple(..) => u.origin().ascii_serialization(),
        _ if u.scheme() == "file" => "A file".to_string(),
        _ => format!("{}:", u.scheme()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Display, Manifest};

    fn offer() -> Box<apps::Offer> {
        let at = Url::parse("https://a.example/app/m.json").unwrap();
        let json = r##"{"name":"Notes","start_url":"/app/","display":"standalone","theme_color":"#0a6640","icons":[{"src":"i.png","sizes":"192x192"}]}"##;
        apps::Offer { manifest: Manifest::parse(json, &at, &at).unwrap(), icon: crate::layout::Image::new(1, 1, vec![9, 9, 9, 255]) }.into()
    }

    fn window(kept: bool) -> App {
        let mut app = new_app(Url::parse("about:blank").unwrap(), (900, 600), std::sync::Arc::new(|| {}), false);
        if kept {
            let u = |s: &str| Url::parse(s).unwrap();
            app.app = Some(apps::App { key: "k".into(), id: "https://a.example/app/".into(), name: "Notes".into(), start: u("https://a.example/app/"), scope: u("https://a.example/app/"), display: Display::Standalone, theme: Some(Color::rgb(10, 102, 64)), entry: None });
        }
        app.canvas = Canvas::new(900, 600 + chrome_h(kept) as usize);
        app
    }

    fn press(app: &mut App, r: (f32, f32, f32, f32)) {
        app.cursor = ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0);
        let device_id = winit::event::DeviceId::dummy();
        app.event(WindowEvent::MouseInput { device_id, state: ElementState::Pressed, button: MouseButton::Left });
    }

    #[test]
    fn a_site_is_kept_only_when_the_user_says_so() {
        let home = std::env::temp_dir().join(format!("swish-shell-{}", crate::hoard::random_name()));
        let mut app = window(false);
        app.home = Some(home.clone());
        // Nothing to keep: no mark, no entry, and a page that asks is told no.
        assert!(!app.state().app && app.keep_x().is_none());
        app.page_asks(0);
        assert!(app.asking.is_none());
        app.note(0, Note::App(offer()));
        assert!(app.state().app && Act::Keep.enabled(&app.state()));
        let x = app.keep_x().unwrap();
        let f = app.field();
        assert_eq!(app.hit(x, (f.1 + f.3) / 2.0), Hit::Keep);
        // The page asks: the question is there, and nothing is kept yet.
        app.note(0, Note::AskApp);
        assert!(app.asking.is_some());
        app.render(900, 600 + chrome_h(false) as u32);
        let [_, yes, no] = app.ask_places();
        // A press that comes too soon says nothing (drawing may have taken a while).
        app.asking.as_mut().unwrap().since = std::time::Instant::now();
        press(&mut app, yes);
        assert!(app.asking.is_some() && apps::list(&home).is_empty());
        press(&mut app, no);
        assert!(app.asking.is_none() && apps::list(&home).is_empty() && app.launched.is_empty());
        // Enter alone does not say yes either.
        app.run(Act::Keep);
        let back = |app: &mut App| app.asking.as_mut().unwrap().since = std::time::Instant::now() - SOON;
        back(&mut app);
        app.key_event(&Key::Named(NamedKey::Enter), None, true, false);
        assert!(app.asking.is_some() && apps::list(&home).is_empty());
        app.key_event(&Key::Named(NamedKey::Escape), None, true, false);
        assert!(app.asking.is_none());
        app.run(Act::Keep);
        back(&mut app);
        press(&mut app, yes);
        assert_eq!(apps::list(&home).iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Notes"]);
        assert_eq!(app.launched, ["--app=https://a.example/app/"]);
        assert!(app.keep_x().is_none());
        // Going to another page takes the question away with the offer.
        app.note(0, Note::App(offer()));
        app.run(Act::Keep);
        let id = app.tabs[0].load_id;
        app.note(0, Note::Loaded { id, url: Url::parse("https://b.example/").unwrap(), push: true });
        assert!(app.asking.is_none() && app.tabs[0].offer.is_none());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_microphone_is_asked_for_in_the_tab_on_show_and_a_sign_says_it_is_on() {
        let mut app = window(false);
        let size = (900, 600 + chrome_h(false) as u32);
        let red = |app: &mut App| {
            app.render(size.0, size.1);
            app.canvas.px.iter().filter(|p| **p & 0xFFFFFF == 0xD02020).count()
        };
        assert_eq!(red(&mut app), 0);
        app.note(0, Note::AskMicrophone(Url::parse("https://a.example/talk").unwrap()));
        // While something else is being asked, this waits.
        app.note(0, Note::App(offer()));
        app.run(Act::Keep);
        app.render(size.0, size.1);
        assert!(matches!(app.asking.as_ref().unwrap().about, About::Keep(_)));
        app.answer(false);
        app.render(size.0, size.1);
        assert!(matches!(&app.asking.as_ref().unwrap().about, About::Microphone(u) if u.path() == "/talk"));
        let [_, yes, no] = app.ask_places();
        press(&mut app, yes);
        assert!(app.asking.is_some(), "too soon to be meant");
        press(&mut app, no);
        assert!(app.asking.is_none() && app.tabs[0].would_listen.is_none());
        app.note(0, Note::Microphone(true));
        assert!(red(&mut app) > 50);
        app.note(0, Note::Microphone(false));
        assert_eq!(red(&mut app), 0);
        let mut app = window(true);
        app.note(0, Note::Microphone(true));
        app.render(900, 600 + BAR as u32);
        assert!(app.canvas.px.iter().any(|p| *p & 0xFFFFFF == 0xD02020), "an app has no tabs to show it in");
    }

    #[test]
    fn where_a_page_is_from_is_said_of_files_too() {
        let said = |u: &str| from_where(&Url::parse(u).unwrap());
        assert_eq!((said("https://a.example:8443/x"), said("file:///C:/app/index.html"), said("data:text/html,x")), ("https://a.example:8443".into(), "A file".into(), "data:".into()));
    }

    #[test]
    fn a_page_reads_the_clipboard_only_when_the_user_says_so() {
        let mut app = window(false);
        app.note(0, Note::AskClip("https://a.example".into()));
        assert!(app.asking.is_some());
        app.render(900, 600 + chrome_h(false) as u32);
        // Neither a press that comes too soon nor Enter alone says yes.
        let yes = app.ask_places()[1];
        app.asking.as_mut().unwrap().since = std::time::Instant::now();
        press(&mut app, yes);
        app.asking.as_mut().unwrap().since = std::time::Instant::now() - SOON;
        app.key_event(&Key::Named(NamedKey::Enter), None, true, false);
        assert!(app.asking.is_some());
        press(&mut app, yes);
        assert!(app.asking.is_none());
        // A page that is not on show is not asked about.
        app.run(Act::NewTab);
        app.note(0, Note::AskClip("https://a.example".into()));
        assert!(app.active != 0 && app.asking.is_none());
    }

    #[test]
    fn an_app_has_a_window_without_tabs_and_stays_in_its_scope() {
        let mut app = window(true);
        assert_eq!((app.chrome(), app.viewport()), (BAR, (900.0, 600.0)));
        app.tabs[0].url = Some(Url::parse("https://a.example/app/").unwrap());
        app.render(900, 600 + BAR as u32);
        assert_eq!(app.canvas.px[(3 * 900 + 400) as usize] & 0xFFFFFF, 0x0A6640);
        assert_eq!((app.title(""), app.title("Two"), app.title("Notes: two")), ("Notes".into(), "Notes - Two".into(), "Notes: two".into()));
        let u = |s: &str| Url::parse(s).unwrap();
        app.note(0, Note::Navigate(u("https://b.example/x")));
        app.note(0, Note::Navigate(u("https://a.example/other")));
        app.note(0, Note::OpenTab(u("https://a.example/app/two")));
        assert_eq!(app.launched, ["https://b.example/x", "https://a.example/other", "https://a.example/app/two"]);
        assert!(app.tabs.len() == 1 && app.tabs[0].loading.is_none());
        app.note(0, Note::Navigate(u("javascript:1")));
        assert_eq!(app.launched.len(), 3);
        // The browser's own keys do nothing here.
        app.mods = ModifiersState::CONTROL;
        for k in ["t", "l", "j", "h", "n", "o"] {
            app.key_event(&Key::Character(k.into()), None, true, false);
        }
        assert!(app.tabs.len() == 1 && !app.editing && app.tabs[0].loading.is_none() && app.launched.len() == 3);
        let end = if OWN_FRAME { 900.0 - 3.0 * WIN_W } else { 900.0 };
        assert_eq!((app.hit(end - 10.0, 10.0), app.hit(20.0, 20.0)), (Hit::AppMenu, if OWN_FRAME { Hit::Drag } else { Hit::None }));
        app.open_app_menu();
        assert!(app.menu.as_ref().is_some_and(|m| m.rows.contains(&Some(Act::InBrowser)) && !m.rows.contains(&Some(Act::RemoveApp))));
        app.close_menu();
        app.run(Act::InBrowser);
        assert_eq!(app.launched.last().unwrap(), "https://a.example/app/");
        // Within its scope it goes on in the same window.
        app.note(0, Note::Navigate(u("https://a.example/app/two")));
        assert_eq!(app.tabs[0].loading.as_ref().unwrap().url.path(), "/app/two");
    }
}
