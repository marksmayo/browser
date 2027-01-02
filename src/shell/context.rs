//! The menu for a place on the page: when it is asked for, with the other button or a key, where it
//! opens, and those of its entries that are about what is at the place.
//!
//! The page is asked first, as it may have a menu of its own, and says what is there. The window does
//! not wait for that: whatever the user does next takes the question back.

use super::{App, CursorIcon, Hit, Tab};
use crate::interact::aside::{Got, Turn, Want, ON_RELEASE};
use crate::interact::Spot;
use crate::menu::{self, Act, State};
use crate::tabhost::Cmd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;
use url::Url;
use winit::keyboard::{Key, NamedKey};

/// What the window remembers between the parts of it.
pub(super) struct Aside {
    /// Counts the menus asked for, so that an answer that comes late is not taken for the one waited for.
    id: u64,
    /// The button went down on the page and is still down; and so did the key.
    down: bool,
    key: bool,
    /// The point of the document the menu is about.
    point: (f32, f32),
    /// What came of saving, for the user to be told.
    told: (Sender<String>, Receiver<String>),
    /// The user has said that the window may close, though files are on their way.
    pub(super) leave: bool,
    /// Where a test would have a file put, and what the user would have been asked.
    #[cfg(test)]
    pub answer: Option<PathBuf>,
    #[cfg(test)]
    pub asked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Aside {
    pub(super) fn new() -> Aside {
        Aside {
            id: 0,
            down: false,
            key: false,
            point: (0.0, 0.0),
            told: channel(),
            leave: false,
            #[cfg(test)]
            answer: None,
            #[cfg(test)]
            asked: Default::default(),
        }
    }
}

/// The address of a search for some words.
pub(super) fn search(words: &str) -> Url {
    let q: String = url::form_urlencoded::byte_serialize(words.as_bytes()).collect();
    Url::parse(&format!("https://html.duckduckgo.com/html/?q={q}")).unwrap()
}

/// The ways there are to ask where to save a file called `name`, the best first. Each writes the path
/// chosen, after asking whether a file that is there is to be replaced. The name is never a part of what is run.
fn commands(name: &str, folder: Option<&Path>) -> Vec<Command> {
    let folder = folder.filter(|f| f.is_dir());
    let ending = name.rsplit_once('.').map(|n| n.1).filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()));
    if cfg!(windows) {
        let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; \
            $f = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }; \
            $d = New-Object System.Windows.Forms.SaveFileDialog; $d.Title = 'Save as'; $d.OverwritePrompt = $true; \
            $d.FileName = $env:SWISH_NAME; $d.Filter = $env:SWISH_FILTER; $d.InitialDirectory = $env:SWISH_FOLDER; \
            if ($d.ShowDialog($f) -eq 'OK') { [Console]::Out.Write($d.FileName) }";
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script]);
        let filter = ending.map_or(String::new(), |e| format!("{} files|*.{e}|", e.to_uppercase()));
        c.env("SWISH_NAME", name).env("SWISH_FILTER", filter + "All files|*.*").env("SWISH_FOLDER", folder.map(|f| f.as_os_str().to_owned()).unwrap_or_default());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window of its own.
            c.creation_flags(0x0800_0000);
        }
        return vec![c];
    }
    if cfg!(target_os = "macos") {
        let mut c = Command::new("osascript");
        let place = if folder.is_some() { " default location (POSIX file (item 2 of argv))" } else { "" };
        for line in ["on run argv", &format!("return POSIX path of (choose file name with prompt \"Save as\" default name (item 1 of argv){place})"), "end run"] {
            c.args(["-e", line]);
        }
        // A name that begins with a dash is not to be taken for an option.
        c.arg("--").arg(name).args(folder);
        return vec![c];
    }
    let whole = folder.map_or_else(|| PathBuf::from(name), |f| f.join(name));
    let mut z = Command::new("zenity");
    let mut first = std::ffi::OsString::from("--filename=");
    first.push(&whole);
    z.args(["--file-selection", "--save", "--confirm-overwrite", "--title=Save as"]).arg(first);
    let mut k = Command::new("kdialog");
    k.args(["--title", "Save as", "--getsavefilename"]).arg(if whole.is_absolute() { whole } else { Path::new(".").join(whole) });
    vec![z, k]
}

/// Ask the user where to save a file. `None` if there is no way to; nothing in it if they would rather not.
pub(crate) fn ask(name: &str) -> super::Chosen {
    // No test ever opens one.
    if cfg!(test) {
        return None;
    }
    // One at a time, however many were asked for.
    static ASKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ASKING.lock();
    let out = commands(name, crate::downloads::folder().as_deref()).into_iter().find_map(|mut c| c.stdin(Stdio::null()).stderr(Stdio::null()).output().ok())?;
    let text = String::from_utf8_lossy(&out.stdout).trim_end_matches(['\r', '\n']).to_string();
    Some(Some(PathBuf::from(text)).filter(|p| p.is_absolute()))
}

/// Save what was fetched where the user says. Answers what to tell them, if anything.
fn keep(got: Result<Got, String>, ask: impl FnOnce(&str) -> super::Chosen) -> String {
    let done = got.and_then(|g| match ask(&g.name) {
        // What is on its way goes on meanwhile, and tells by itself how it ends.
        said if g.job.is_some() => {
            let job = g.job.unwrap();
            match &said {
                Some(Some(path)) => job.put(crate::downloads::Place::At(path.clone())),
                _ => job.cancel(),
            }
            said.map(|_| String::new()).ok_or("there is nothing on this system to ask where with".to_string())
        }
        None => Err("there is nothing on this system to ask where with".to_string()),
        Some(None) => Ok(String::new()),
        Some(Some(path)) => crate::downloads::put(&path, &g.bytes, &g.from).map(|k| format!("{} is saved in {}", k.name, path.parent().unwrap_or(&path).display())),
    });
    done.unwrap_or_else(|e| format!("Not saved: {e}"))
}

impl App {
    /// Have it told here what becomes of downloads.
    pub(super) fn hear(&self) {
        let (told, wake) = (self.aside.told.0.clone(), self.wake.clone());
        crate::downloads::listen(move |text| {
            let _ = told.send(text);
            wake();
        });
    }

    /// May the window close? If files are on their way, the user is asked first.
    pub(super) fn may_close(&mut self) -> bool {
        let n = crate::downloads::under_way();
        if n > 0 && !self.aside.leave {
            self.ask_to_leave(n);
        }
        n == 0 || self.aside.leave
    }

    /// Whatever the user does, a menu that was asked for and has not come is not wanted any more.
    pub(super) fn aside_over(&mut self) {
        self.spot_at = None;
    }

    /// Ask the page for a menu. Answers the number it is to answer with.
    fn aside_ask(&mut self, at: (f32, f32)) -> u64 {
        self.aside.id += 1;
        self.spot_at = Some(at);
        self.aside.id
    }

    /// The other button went down on the page.
    pub(super) fn other_down(&mut self) {
        if self.editing {
            self.sync_address();
        }
        self.aside.down = true;
        self.steady();
        self.other_turn(true);
    }

    /// It came up, wherever that is.
    pub(super) fn other_up(&mut self) {
        if std::mem::take(&mut self.aside.down) {
            self.other_turn(false);
        }
    }

    fn other_turn(&mut self, down: bool) {
        let (x, y) = self.on_page();
        let over = self.hit(self.cursor.0, self.cursor.1) == Hit::Page;
        let ask = (down != ON_RELEASE && over && self.menu.is_none()).then(|| self.aside_ask(self.cursor));
        self.aside.point = (x, y);
        let mods = self.held();
        self.tabs[self.active].remote.send(Cmd::Other(Turn { x, y, down, mods, ask }));
    }

    /// The keys that open the menu for what is in hand: the one made for it, and Shift+F10. On Windows the
    /// first does so as it comes up. Answers whether the key was used up.
    pub(super) fn aside_key(&mut self, key: &Key, pressed: bool, repeat: bool) -> bool {
        let own = matches!(key, Key::Named(NamedKey::ContextMenu));
        let f10 = matches!(key, Key::Named(NamedKey::F10)) && self.mods.shift_key() && !self.mods.control_key() && !self.mods.alt_key();
        if pressed && !matches!(key, Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super)) {
            self.aside_over();
        }
        if !own && !(f10 && pressed) {
            return false;
        }
        if pressed {
            if repeat {
                return true;
            }
            self.alt_alone = false;
            self.aside.key = false;
            if self.menu.is_some() {
                self.close_menu();
                return true;
            }
            if self.editing || self.finding() {
                self.line_menu();
                return true;
            }
            self.steady();
            if own && ON_RELEASE {
                // The page hears of it like any other key.
                self.aside.key = true;
                return false;
            }
        } else if !std::mem::take(&mut self.aside.key) || self.menu.is_some() || self.editing {
            return false;
        }
        let id = self.aside_ask((0.0, self.chrome()));
        let (name, mods) = (super::key_name(key), self.held());
        self.tabs[self.active].remote.send(Cmd::MenuKey { name, mods, down: pressed, id });
        true
    }

    /// The menu for the line of text that has the keys: the address, or what is looked for.
    fn line_menu(&mut self) {
        let at = if self.editing {
            let f = self.field();
            (f.0 + 12.0 * self.scale, f.3)
        } else {
            self.find_rect().map_or((0.0, self.chrome()), |r| (r.0 + 12.0 * self.scale, r.3))
        };
        self.spot = Default::default();
        self.open_at(menu::line_context(), at, false);
        self.first_in_hand();
    }

    fn first_in_hand(&mut self) {
        let st = self.state();
        if let Some(m) = &mut self.menu {
            m.at = menu::step(&m.rows, &st, None, false);
        }
    }

    /// The page of a tab left the menu to the window, and says what is at the place.
    pub(super) fn spot_told(&mut self, i: usize, spot: Spot) {
        self.tabs[i].editable = spot.editable;
        if i != self.active || spot.id != self.aside.id || self.asking.is_some() {
            return;
        }
        let Some(mut at) = self.spot_at.take() else { return };
        let by_key = spot.at;
        if let Some(p) = by_key {
            self.aside.point = p;
            let (s, top) = (self.page_scale(i), self.chrome());
            at = (p.0 * s, ((p.1 - self.tabs[i].scroll) * s + top).clamp(top, self.canvas.h as f32));
        }
        self.menu = None;
        self.spot = spot;
        // What can be cut and copied is what the page says, though the address may have the keys meanwhile.
        let e = self.spot.editable;
        let st = State { cut: e.field && e.picked, copy: e.picked, paste: e.field, ..self.state() };
        self.open_at(menu::context(&st, e.field), at, true);
        if by_key.is_some() {
            self.first_in_hand();
        }
    }

    /// What the entries of the menu depend on that are about the place.
    pub(super) fn spot_state(&self) -> State {
        let s = &self.spot;
        let url = self.tabs[self.active].url.as_ref();
        State {
            link: s.link.is_some(),
            goes: s.goes,
            picture: s.picture.is_some(),
            drawn: s.drawn,
            sought: !s.text.is_empty(),
            framed: s.framed,
            frame: s.frame.is_some(),
            slip: s.slip.is_some(),
            words: std::array::from_fn(|i| s.slip.as_ref().and_then(|s| s.best.get(i)).map_or(menu::Word::default(), |w| menu::Word::new(w))),
            keeps: url.is_some_and(|u| u.as_str() != "about:blank"),
            ..State::default()
        }
    }

    /// A tab is about to be opened for what the menu was opened at: the page or the frame that it is in led there.
    pub(super) fn led_aside(&self, url: &Url) {
        let nobody = || Url::parse("data:,").ok();
        let from = if self.spot.framed { self.spot.frame.clone().or_else(nobody) } else { self.tabs[self.active].url.clone() };
        from.into_iter().for_each(|f| crate::apart::opens(url, f));
    }

    /// Open an address in a tab beside the one on show, or in the browser if this is the window of an app.
    fn open_aside(&mut self, url: Url) {
        if self.app.is_some() {
            return self.in_browser(&url);
        }
        self.tabs.push(Tab::new(&self.wake));
        self.load_tab(self.tabs.len() - 1, url, true);
    }

    /// Fetch something, ask the user where to have it, and put it there. None of it is waited for.
    fn save(&mut self, want: Want) {
        let (told, wake) = (self.aside.told.0.clone(), self.wake.clone());
        #[cfg(test)]
        let (answer, asked) = (self.aside.answer.clone(), self.aside.asked.clone());
        let tell = move |got: Result<Got, String>| {
            #[cfg(test)]
            let ask = |name: &str| {
                asked.lock().unwrap().push(name.to_string());
                Some(answer.clone()).filter(|_| ask(name).is_none())
            };
            let _ = told.send(keep(got, ask));
            wake();
        };
        self.tabs[self.active].remote.send(Cmd::Save(want, Box::new(move |got| {
            // The user may take a while to choose, and the page does not wait for that either.
            let spawned = std::thread::Builder::new().name("save as".into()).spawn(move || tell(got));
            if let Err(e) = spawned {
                eprintln!("error: nothing was saved: {e}");
            }
        })));
        self.notice = Some(("Fetching it to be saved\u{2026}".into(), Instant::now()));
    }

    /// Take in what came of saving.
    pub(super) fn saved(&mut self) {
        while let Ok(text) = self.aside.told.1.try_recv() {
            self.notice = Some((text, Instant::now())).filter(|n| !n.0.is_empty());
            self.redraw();
        }
    }

    /// Do what an entry about the place stands for.
    pub(super) fn aside_run(&mut self, act: Act) {
        match act {
            Act::OpenPicture => {
                if let Some(url) = self.spot.picture.take() {
                    self.led_aside(&url);
                    self.open_aside(url);
                }
            }
            Act::OpenFrame => {
                if let Some(url) = self.spot.frame.clone() {
                    self.led_aside(&url);
                    self.open_aside(url);
                }
            }
            Act::OpenLinkWindow | Act::OpenLinkPrivate => {
                if let Some(url) = self.spot.link.take() {
                    // What a page made in its memory is only to be had from this browser.
                    if url.scheme() == "blob" {
                        self.open_aside(url);
                    } else {
                        self.open_window(url.as_str(), act == Act::OpenLinkPrivate || crate::ext::private(), None);
                    }
                }
            }
            Act::LookUp => {
                let url = search(&self.spot.text);
                self.open_aside(url);
            }
            Act::SaveLink => self.save(Want::Link),
            Act::SavePicture => self.save(Want::Picture),
            Act::SavePage => self.save(Want::Page),
            Act::ReloadFrame => self.tabs[self.active].remote.send(Cmd::ReloadFrame),
            Act::Inspect => self.dev_at(self.aside.point),
            Act::Respell(i) => {
                if let Some(word) = self.spot.slip.take().and_then(|s| s.best.into_iter().nth(i as usize)) {
                    self.tabs[self.active].remote.send(Cmd::Respell(word));
                }
            }
            Act::Learn => {
                if let Some(s) = self.spot.slip.take() {
                    crate::spell::learn(&s.word);
                    self.tabs[self.active].remote.send(Cmd::Respell(String::new()));
                }
            }
            _ => {}
        }
        if let Some(w) = &self.window {
            w.set_cursor(CursorIcon::Default);
        }
        self.redraw();
    }

    /// For a picture of the window: press the other button at the place that `page:X,Y` names, and wait for the menu.
    pub(super) fn aside_show(&mut self, name: &str) -> bool {
        let Some((x, y)) = name.strip_prefix("page:").and_then(|p| p.split_once(',')) else { return false };
        let (Ok(x), Ok(y)) = (x.trim().parse::<f32>(), y.trim().parse::<f32>()) else { return false };
        self.cursor = (x * self.page_scale(self.active), self.chrome() + y * self.page_scale(self.active));
        self.other_down();
        self.other_up();
        while self.menu.is_none() {
            let Ok(note) = self.tabs[self.active].remote.rx.recv_timeout(std::time::Duration::from_secs(3)) else { break };
            self.note(self.active, note);
        }
        true
    }

    /// A press of the other button while a menu is open: outside it, the menu closes and the press counts
    /// for what is there. Answers whether it does.
    pub(super) fn aside_again(&mut self) -> bool {
        let (x, y) = self.cursor;
        let out = self.panel().is_some_and(|p| !p.holds(x, y));
        if out {
            self.close_menu();
        }
        out
    }
}
