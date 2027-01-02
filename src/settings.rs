//! What the user can set. `ALL` names every setting there is, with what it is without anybody
//! having set it and what it may be; the page that shows them (`page`) is made from it, and the
//! parts of the browser ask here (`get`, `on` and the functions after them) at the moment they need to know.
//!
//! What was set is in `settings.json` in the profile: an object of names and words. A name that is
//! not known here, as a later Swish may have left, is kept as it is. A word that a setting cannot
//! be counts as not there, and a file that cannot be read as none; it is then set aside, not
//! written over. Before there was that file, two settings were files of their own (`Setting::mark`):
//! these are read for as long as the file says nothing of them.
//!
//! Every window is a process of its own: each looks at the file again now and then. What the
//! command line says goes before all of it, for that run (`given`).

use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};
use url::Url;

pub mod page;

const FILE: &str = "settings.json";
/// Where a file goes that could not be read, before another is written in its place.
const DAMAGED: &str = "settings.damaged";
/// No file of settings is longer than this, and no word in it longer than that.
const MOST_FILE: u64 = 1 << 20;
const MOST_TEXT: usize = 2048;

/// What a setting can be.
pub enum Kind {
    /// "on" or "off".
    Switch,
    /// One of these, each with what it is called.
    Choice(&'static [(&'static str, &'static str)]),
    /// Words of the user's, and what is made of them or why they will not do. None at all always will.
    Text(fn(&str) -> Result<String, String>),
}

pub struct Setting {
    pub id: &'static str,
    /// The part of the page it is in: one of `GROUPS`.
    pub group: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    /// Other words that people may look for it by.
    pub words: &'static str,
    pub kind: Kind,
    /// What it is unless the user says otherwise.
    pub usual: &'static str,
    /// The file that stood for it before there was one for all, and what it is when that is there.
    pub mark: Option<(&'static str, &'static str)>,
    /// It can tell where the user goes: a private window writes it nowhere.
    pub tells: bool,
    /// It has a meaning only when this other one is so.
    pub with: Option<(&'static str, &'static str)>,
    /// What else there is to say when it has been changed.
    pub after: &'static str,
}

const RELOAD: &str = "Pages that are open already change when you reload them.";

const PLAIN: Setting = Setting { id: "", group: "", name: "", about: "", words: "", kind: Kind::Switch, usual: "off", mark: None, tells: false, with: None, after: "" };

/// The parts of the page, in their order.
pub const GROUPS: [&str; 6] = ["At the start", "Appearance", "Search", "Privacy", "Pages", "Network"];

/// The sizes of `menu::ZOOMS`, in hundredths.
const SIZES: &[(&str, &str)] = &[
    ("30", "30%"), ("50", "50%"), ("67", "67%"), ("80", "80%"), ("90", "90%"), ("100", "100%"), ("110", "110%"), ("125", "125%"), ("150", "150%"), ("175", "175%"), ("200", "200%"),
    ("250", "250%"), ("300", "300%"), ("400", "400%"), ("500", "500%"),
];

/// Where each of the choices for searching has its answers: `%s` is for what is looked for.
const ENGINES: [(&str, &str); 7] = [
    ("duckduckgo", "https://html.duckduckgo.com/html/?q=%s"),
    ("google", "https://www.google.com/search?q=%s"),
    ("bing", "https://www.bing.com/search?q=%s"),
    ("brave", "https://search.brave.com/search?q=%s"),
    ("ecosia", "https://www.ecosia.org/search?q=%s"),
    ("startpage", "https://www.startpage.com/do/search?q=%s"),
    ("wikipedia", "https://en.wikipedia.org/wiki/Special:Search?search=%s"),
];

pub static ALL: &[Setting] = &[
    Setting {
        id: "start",
        group: "At the start",
        name: "Swish starts with",
        about: "What is there when you open the browser. An address given to it opens all the same.",
        words: "startup open home page homepage session restore tabs continue launch",
        kind: Kind::Choice(&[("new", "A new tab"), ("continue", "The tabs it was closed with"), ("page", "A page of your choice")]),
        usual: "new",
        mark: Some(("continue", "continue")),
        after: "It shows the next time Swish starts.",
        ..PLAIN
    },
    Setting {
        id: "start-page",
        group: "At the start",
        name: "The page to start with",
        about: "An address on the web, or the whole path of a file.",
        words: "startup home page homepage address",
        kind: Kind::Text(as_page),
        usual: "",
        tells: true,
        with: Some(("start", "page")),
        after: "It shows the next time Swish starts.",
        ..PLAIN
    },
    Setting { id: "bar", group: "Appearance", name: "Bookmarks bar", about: "Show your bookmarks under the toolbar. Ctrl+Shift+B does the same.", words: "favourites favorites toolbar", mark: Some(("bookmarks-bar", "on")), ..PLAIN },
    Setting {
        id: "zoom",
        group: "Appearance",
        name: "Size of pages",
        about: "How large pages are shown until you make one larger or smaller.",
        words: "zoom text font larger smaller scale percent",
        kind: Kind::Choice(SIZES),
        usual: "100",
        ..PLAIN
    },
    Setting {
        id: "colours",
        group: "Appearance",
        name: "Colours of pages",
        about: "Which colours pages are asked for. Many have only one set, and stay as they are.",
        words: "theme dark mode light night colors scheme",
        kind: Kind::Choice(&[("light", "Light"), ("dark", "Dark")]),
        usual: "light",
        ..PLAIN
    },
    Setting {
        id: "search",
        group: "Search",
        name: "Search the web with",
        about: "Where words typed in the address field are looked for.",
        words: "engine address bar omnibox default",
        kind: Kind::Choice(&[("duckduckgo", "DuckDuckGo"), ("google", "Google"), ("bing", "Bing"), ("brave", "Brave Search"), ("ecosia", "Ecosia"), ("startpage", "Startpage"), ("wikipedia", "Wikipedia"), ("own", "Another address")]),
        usual: "duckduckgo",
        ..PLAIN
    },
    Setting {
        id: "search-address",
        group: "Search",
        name: "The address to search with",
        about: "Write %s where the words go, as in https://search.example/?q=%s",
        words: "engine custom own url",
        kind: Kind::Text(as_search),
        usual: "",
        tells: true,
        with: Some(("search", "own")),
        ..PLAIN
    },
    Setting {
        id: "trackers",
        group: "Privacy",
        name: "Block trackers",
        about: "Ask nothing of hosts that are known to follow people from site to site. Turn it off if a site does not work without them.",
        words: "tracking protection ads advertising analytics",
        usual: "on",
        after: RELOAD,
        ..PLAIN
    },
    Setting {
        id: "scripts",
        group: "Pages",
        name: "JavaScript",
        about: "Let pages run scripts. Many sites do not work without. The pages of Swish itself go on running theirs.",
        words: "scripting content javascript js",
        usual: "on",
        after: RELOAD,
        ..PLAIN
    },
    Setting {
        id: "proxy",
        group: "Network",
        name: "Proxy",
        about: "Reach the network through an HTTP proxy, such as http://proxy.example:3128. Empty for none, or for the one that the environment names. A name and password in it are kept as plain text in your profile.",
        words: "server connection http between",
        kind: Kind::Text(as_proxy),
        usual: "",
        tells: true,
        after: "What is asked for from now on goes that way, but for WebSockets.",
        ..PLAIN
    },
    Setting {
        id: "certificates",
        group: "Network",
        name: "Certificates to trust as well",
        about: "The whole path of a PEM file, for a network that puts a certificate of its own in between. Whoever has the key to one of them can read all that you send.",
        words: "security tls ssl authority root ca https",
        kind: Kind::Text(as_certificates),
        usual: "",
        after: "It holds for the connections made from now on.",
        ..PLAIN
    },
];

pub fn setting(id: &str) -> Option<&'static Setting> {
    ALL.iter().find(|s| s.id == id)
}

impl Setting {
    /// What a word comes to as this setting, or why it cannot be that.
    fn take(&self, word: &str) -> Result<String, String> {
        let word = word.trim();
        if word.len() > MOST_TEXT || word.contains(char::is_control) {
            return Err("That is too long, or has characters in it that cannot be there.".into());
        }
        match &self.kind {
            Kind::Switch if matches!(word, "on" | "off") => Ok(word.into()),
            Kind::Choice(list) if list.iter().any(|c| c.0 == word) => Ok(word.into()),
            Kind::Text(_) if word.is_empty() => Ok(String::new()),
            Kind::Text(check) => check(word),
            _ => Err("That is not one of the choices.".into()),
        }
    }

    /// Can the file have this for it? What is written of a file on the disk was looked at when it
    /// was set, and is not again: the disk may be away for a moment.
    fn holds(&self, word: &str) -> bool {
        self.id == "certificates" && word.len() <= MOST_TEXT && !word.contains(char::is_control) || self.take(word).is_ok_and(|w| w == word)
    }
}

// ---------------------------------------------------------------- what can be typed

/// An address typed without saying how it is reached is one of the web.
fn address(text: &str, scheme: &str) -> Option<(String, Url)> {
    let text = if text.contains("://") { text.to_string() } else { format!("{scheme}://{text}") };
    let url = Url::parse(&text).ok()?;
    Some((text, url))
}

fn as_page(text: &str) -> Result<String, String> {
    if Path::new(text).is_absolute() {
        return Url::from_file_path(text).map(String::from).map_err(|_| "That is not the path of a file.".into());
    }
    match address(text, "https") {
        Some((_, url)) if matches!(url.scheme(), "http" | "https") && url.has_host() || url.scheme() == "file" => Ok(url.into()),
        _ => Err("That is not the address of a page.".into()),
    }
}

fn as_search(text: &str) -> Result<String, String> {
    if text.matches("%s").count() != 1 {
        return Err("There has to be one %s in it, where the words go.".into());
    }
    let with = |words: &str| address(&text.replace("%s", words), "https").map(|a| a.1).filter(|u| matches!(u.scheme(), "http" | "https"));
    match (with("a"), with("b")) {
        // Words do not choose the host they are sent to.
        (Some(a), Some(b)) if a.origin() == b.origin() && a.username() == b.username() && a.password() == b.password() => Ok(if text.contains("://") { text.into() } else { format!("https://{text}") }),
        _ => Err("That is not the address of a search.".into()),
    }
}

fn as_proxy(text: &str) -> Result<String, String> {
    let Some((text, url)) = address(text, "http") else { return Err("That is not the address of a proxy.".into()) };
    if url.scheme() != "http" {
        return Err("Swish can only use an HTTP proxy, whose address begins with http://".into());
    }
    let text = text.trim_end_matches('/');
    if !url.has_host() || url.path().len() > 1 || url.query().is_some() || url.fragment().is_some() || ureq::Proxy::new(text).is_err() {
        return Err("That is not the address of a proxy.".into());
    }
    Ok(text.into())
}

fn as_certificates(text: &str) -> Result<String, String> {
    let text = text.trim_matches('"');
    let path = Path::new(text);
    if !path.is_absolute() {
        return Err("The whole path is needed, from the drive or the root on.".into());
    }
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= 16 * MOST_FILE) {
        return Err("There is no such file, or it is too large to be one of certificates.".into());
    }
    let found = std::fs::read_to_string(path).map(|t| crate::net::pem_certificates(&t).len()).unwrap_or(0);
    if found == 0 { Err("No certificate is in that file, as PEM has them.".into()) } else { Ok(text.into()) }
}

// ---------------------------------------------------------------- what was set

/// What a file is like on the disk.
type Sign = Option<(u64, SystemTime)>;

#[derive(Default)]
struct Held {
    /// What the file says, as far as it can be used.
    said: BTreeMap<&'static str, String>,
    /// What was set in this private window, and is written nowhere.
    aside: BTreeMap<&'static str, String>,
    seen: Sign,
    looked: Option<Instant>,
    /// Counts the changes.
    stamp: u64,
}

#[cfg(not(test))]
fn with<R>(f: impl FnOnce(&mut Held) -> R) -> R {
    static HELD: std::sync::Mutex<Option<Held>> = std::sync::Mutex::new(None);
    f(HELD.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// Each test has settings of its own, as it has a profile of its own.
#[cfg(test)]
fn with<R>(f: impl FnOnce(&mut Held) -> R) -> R {
    thread_local!(static HELD: std::cell::RefCell<(PathBuf, Held)> = std::cell::RefCell::default());
    HELD.with(|h| {
        let (dir, mut h) = (crate::places::test_dir(), h.borrow_mut());
        if h.0 != dir {
            *h = (dir, Held::default());
        }
        f(&mut h.1)
    })
}

/// The profile folder; in a test never that of whoever runs it.
fn home() -> Option<PathBuf> {
    #[cfg(test)]
    return Some(crate::places::test_dir());
    #[cfg(not(test))]
    crate::ext::profile_dir()
}

fn sign(path: &Path) -> Sign {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// What a file of settings holds, if it is one.
fn object(text: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str(text) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

impl Held {
    /// Read the file, if it was not read yet or was written since. Another window's changes are
    /// seen within a second.
    fn look(&mut self) {
        if self.looked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        let first = self.looked.is_none();
        self.looked = Some(Instant::now());
        let Some(home) = home() else { return };
        let now = sign(&home.join(FILE));
        if first || now != self.seen {
            self.read(&home, now);
        }
    }

    fn read(&mut self, home: &Path, now: Sign) {
        self.seen = now;
        let text = now.filter(|s| s.0 <= MOST_FILE).and_then(|_| std::fs::read_to_string(home.join(FILE)).ok());
        let file = text.and_then(|t| object(&t)).unwrap_or_default();
        let mut said = BTreeMap::new();
        for s in ALL {
            let word = match file.get(s.id) {
                Some(v) => v.as_str().filter(|w| s.holds(w)).map(str::to_string),
                None => s.mark.filter(|m| home.join(m.0).exists()).map(|m| m.1.to_string()),
            };
            word.and_then(|w| said.insert(s.id, w));
        }
        if said != self.said {
            self.said = said;
            self.stamp += 1;
        }
    }

    fn value(&self, s: &Setting) -> String {
        self.aside.get(s.id).or(self.said.get(s.id)).cloned().unwrap_or_else(|| s.usual.into())
    }
}

/// Change the file: `f` is given all that it holds.
fn write(f: impl FnOnce(&mut Map<String, Value>)) -> Result<(), String> {
    let Some(home) = home() else { return Err("there is no folder to keep settings in".into()) };
    let path = home.join(FILE);
    let done = crate::places::store::keep(&home, FILE, |old| {
        let mut all = match old.as_deref().map(object) {
            Some(Some(all)) => all,
            None if !path.exists() => Map::new(),
            // What is there is no file of settings: somebody may still want to see what it was.
            _ => {
                std::fs::copy(&path, home.join(DAMAGED)).ok()?;
                Map::new()
            }
        };
        f(&mut all);
        serde_json::to_string_pretty(&Value::Object(all)).ok()
    });
    done.map(|_| ()).ok_or_else(|| format!("{} cannot be written", path.display()))
}

/// Something was changed here: look at the file again, and have the window do so too.
fn changed(h: &mut Held) {
    h.looked = None;
    h.stamp += 1;
    h.look();
}

/// Set something. Answers what it is then, or why it cannot be that.
pub fn set(id: &str, word: &str) -> Result<String, String> {
    let s = setting(id).ok_or("There is no such setting.")?;
    let word = s.take(word)?;
    if s.tells && crate::places::private() {
        with(|h| {
            h.aside.insert(s.id, word.clone());
            changed(h);
        });
    } else {
        write(|all| drop(all.insert(id.into(), word.clone().into()))).map_err(|e| format!("That could not be kept: {e}."))?;
        // The file of old has had its say.
        if let (Some(m), Some(home)) = (s.mark, home()) {
            let _ = std::fs::remove_file(home.join(m.0));
        }
        with(|h| {
            h.aside.remove(s.id);
            changed(h);
        });
    }
    crate::places::touch();
    Ok(word)
}

/// Have everything as it was before anything was set.
pub fn reset() -> Result<(), String> {
    write(|all| ALL.iter().for_each(|s| drop(all.remove(s.id)))).map_err(|e| format!("That could not be done: {e}."))?;
    if let Some(home) = home() {
        ALL.iter().filter_map(|s| s.mark).for_each(|m| drop(std::fs::remove_file(home.join(m.0))));
    }
    with(|h| {
        h.aside.clear();
        changed(h);
    });
    crate::places::touch();
    Ok(())
}

/// A number that is another after every change, here or in another window.
pub fn stamp() -> u64 {
    with(|h| {
        h.look();
        h.stamp
    })
}

// ---------------------------------------------------------------- what the rest asks

/// `--zoom`: the size of the pages of this run.
pub static ZOOM: OnceLock<f32> = OnceLock::new();

/// What the command line, or a variable meant for Swish alone, says a setting is for this run, and what it was that did.
pub fn given(id: &str) -> Option<(String, &'static str)> {
    use std::sync::atomic::Ordering::Relaxed;
    let env = |k: &'static str| std::env::var(k).ok().filter(|v| !v.trim().is_empty()).map(|v| (v, k));
    match id {
        "trackers" => crate::trackers::ALLOWED.load(Relaxed).then(|| ("off".into(), "--allow-trackers")),
        "scripts" => crate::js::NO_SCRIPT.load(Relaxed).then(|| ("off".into(), "--no-script")),
        "zoom" => ZOOM.get().map(|z| (format!("{:.0}", z * 100.0), "--zoom")),
        "proxy" => crate::net::PROXY.get().map(|p| (p.clone(), "--proxy")).or_else(|| env("SWISH_PROXY")),
        "certificates" => crate::net::CA_FILE.get().map(|p| (p.clone(), "--ca-file")).or_else(|| env("SWISH_CA_FILE")),
        _ => None,
    }
}

/// What a setting is now.
pub fn get(id: &str) -> String {
    if let Some(g) = given(id) {
        return g.0;
    }
    let Some(s) = setting(id) else { return String::new() };
    with(|h| {
        h.look();
        h.value(s)
    })
}

/// Is a switch on?
pub fn on(id: &str) -> bool {
    get(id) == "on"
}

/// How large a page is shown that nobody has made larger or smaller.
pub fn zoom() -> f32 {
    get("zoom").parse::<f32>().map_or(1.0, |p| (p / 100.0).clamp(0.3, 5.0))
}

/// Are pages asked to be dark?
pub fn dark() -> bool {
    get("colours") == "dark"
}

/// May the scripts of a page at this address run? Those of the browser's own pages always may,
/// where they are not in a frame.
pub fn scripts(page: &Url) -> bool {
    page.scheme() == "about" && !crate::apart::framed() || on("scripts")
}

/// The page the browser starts with, if the user has chosen one.
pub fn start_page() -> Option<Url> {
    (get("start") == "page").then(|| Url::parse(&get("start-page")).ok()).flatten()
}

/// Where the answers to a search of the web for some words are.
pub fn search(words: &str) -> Url {
    let engine = get("search");
    let of = |id: &str| ENGINES.iter().find(|e| e.0 == id).map(|e| e.1.to_string());
    let to = of(&engine).or_else(|| Some(get("search-address")).filter(|a| !a.is_empty())).unwrap_or_else(|| ENGINES[0].1.into());
    let mut q: String = url::form_urlencoded::byte_serialize(words.trim().as_bytes()).collect();
    // A plus stands for a space only after the question mark.
    if to.find("%s") < to.find('?').or(Some(usize::MAX)) {
        q = q.replace('+', "%20");
    }
    Url::parse(&to.replace("%s", &q)).unwrap_or_else(|_| Url::parse("about:blank").unwrap())
}

/// The go-between that was set, if one was.
pub fn proxy() -> Option<String> {
    Some(get("proxy")).filter(|p| !p.trim().is_empty())
}

/// The file of certificates to trust besides the usual ones.
pub fn certificates() -> Option<String> {
    Some(get("certificates")).filter(|p| !p.trim().is_empty())
}

#[cfg(test)]
#[path = "settings/tests.rs"]
mod tests;
