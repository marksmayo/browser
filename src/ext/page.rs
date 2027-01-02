//! `about:extensions`: where the user sees what is installed, turns it on and off, adds and removes.
//!
//! The page asks the browser by way of `__swish`, as the pages about places do (`places::pages`),
//! and what it may ask for is worth more to a hostile page than anything those can: an extension
//! reads every site. So it is answered here only if all of this holds:
//!
//! - The thread's page was built for this very address by the browser (`new_page`). No script can
//!   bring that about, whatever it does to its own address.
//! - It is not in a frame, and the address is still that one.
//! - For anything but looking, the user has just pressed a button or a key on the page.
//!
//! An extension's scripts never run here (`for_url`), and links and scripts of the web do not lead
//! here (`kept_from`). The page shows words out of packages made by anybody: it writes them as text,
//! and its policy lets no script run but its own. A package is read and shown before it is asked
//! about, and what is then installed is what was read, not what lies under that name by then.

use super::held::{self, Held};
use super::{says, Extension, Package};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use url::Url;

pub const ADDRESS: &str = "about:extensions";

/// What came of looking for a package.
enum Got {
    /// The user chose nothing.
    Nothing,
    /// There is no way to choose here.
    NoChooser,
    Read(PathBuf, Result<Package, String>),
}

#[derive(Default)]
struct Adding {
    /// A package being chosen or read, on a thread of its own.
    coming: Option<Receiver<Got>>,
    /// Packages dropped on the page that have yet to have their turn.
    queue: VecDeque<PathBuf>,
    /// The one the user is asked about, with the number the question has.
    asked: Option<(u64, Package)>,
}

thread_local! {
    /// The page of this thread is this one.
    static OURS: Cell<bool> = const { Cell::new(false) };
    static ADDING: RefCell<Adding> = RefCell::default();
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

/// One chooser at a time, however many of these pages are open.
static CHOOSING: AtomicBool = AtomicBool::new(false);

// A test says beforehand what is chosen: none is ever opened in one.
#[cfg(test)]
thread_local!(static CHOSEN: RefCell<Option<PathBuf>> = const { RefCell::new(None) });

/// A page is about to be built for this address on this thread.
pub fn new_page(url: &Url) {
    OURS.with(|o| o.set(url.as_str() == ADDRESS && !crate::apart::framed()));
    ADDING.with(|a| *a.borrow_mut() = Adding::default());
}

/// Is this page, or that of the settings, not for that one to lead to? Only the browser's own pages
/// link here; a web page that did would only be after having the user press something. (An empty
/// page may be one that a web page has filled.)
pub fn kept_from(from: Option<&Url>, to: &Url) -> bool {
    to.scheme() == "about" && matches!(to.path(), "extensions" | "settings") && from.is_none_or(|f| f.scheme() != "about" || matches!(f.path(), "blank" | "srcdoc"))
}

/// Is the page of this thread the one where extensions are added?
pub fn ours() -> bool {
    OURS.with(Cell::get)
}

/// Files were dropped on the page of this thread: if it is this one, they are packages to add.
pub fn dropped(paths: &[PathBuf]) {
    if OURS.with(Cell::get) {
        ADDING.with(|a| a.borrow_mut().queue.extend(paths.iter().take(20).cloned()));
    }
}

fn shown(h: &Held) -> Value {
    let mut v = told(&h.ext);
    v["on"] = json!(h.on);
    v["kept"] = json!(h.kept);
    v["from"] = json!(h.from);
    v
}

/// What an extension says of itself, and what it may do.
fn told(e: &Extension) -> Value {
    json!({
        "id": e.id, "name": says::plain(&e.name, 75), "version": says::plain(&e.version, 30), "about": says::plain(&e.description, 300),
        "icon": says::icon(e), "rights": says::rights(e),
    })
}

fn list(said: &str) -> Value {
    held::refresh();
    let mut all = held::all();
    all.sort_by_key(|h| (h.ext.name.to_lowercase(), h.ext.id.clone()));
    let broken: Vec<Value> = held::broken().iter().map(|(name, why)| json!({ "id": name, "why": says::plain(why, 200) })).collect();
    json!({ "list": all.iter().map(shown).collect::<Vec<_>>(), "broken": broken, "said": said })
}

/// Read a package away from the page, which goes on meanwhile.
fn read(path: PathBuf) {
    work(move || {
        let got = Package::read(&path);
        Got::Read(path, got)
    });
}

fn work(f: impl FnOnce() -> Got + Send + 'static) {
    let (tx, rx) = channel();
    let spawned = std::thread::Builder::new().name("extension".into()).spawn(move || {
        let _ = tx.send(f());
    });
    match spawned {
        Ok(_) => ADDING.with(|a| a.borrow_mut().coming = Some(rx)),
        Err(_) => CHOOSING.store(false, Ordering::Relaxed),
    }
}

fn choose(folder: bool) {
    #[cfg(test)]
    if let Some(path) = CHOSEN.with(|c| c.borrow_mut().take()) {
        return read(path);
    }
    if CHOOSING.swap(true, Ordering::Relaxed) {
        return;
    }
    work(move || {
        let chosen = if folder { crate::shell::choose_folder("Choose the folder of an extension") } else { crate::shell::choose_file("Add an extension", "Extensions|*.crx;*.xpi;*.zip") };
        CHOOSING.store(false, Ordering::Relaxed);
        match chosen {
            None => Got::NoChooser,
            Some(None) => Got::Nothing,
            Some(Some(path)) => {
                let got = Package::read(&path);
                Got::Read(path, got)
            }
        }
    });
}

/// How far the adding is: still at it, a question for the user, or what came of it.
fn progress() -> Value {
    let waiting = json!({ "waiting": true });
    let got = ADDING.with(|a| {
        let mut a = a.borrow_mut();
        let got = match a.coming.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return Err(waiting.clone()),
            Some(Ok(got)) => Some(got),
            Some(Err(TryRecvError::Disconnected)) | None => None,
        };
        a.coming = None;
        Ok(got)
    });
    let got = match got {
        Ok(got) => got,
        Err(waiting) => return waiting,
    };
    match got {
        None | Some(Got::Nothing) => match ADDING.with(|a| a.borrow_mut().queue.pop_front()) {
            Some(path) => {
                read(path);
                waiting
            }
            None => list(""),
        },
        Some(Got::NoChooser) => {
            let mut v = list("There is nothing on this system to choose files with: type the path of the file or folder.");
            v["type"] = json!(true);
            v
        }
        Some(Got::Read(path, Err(why))) => {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            let mut v = list(&format!("\u{201c}{}\u{201d} was not added. {}", says::plain(&name, 80), reason(&why)));
            v["bad"] = json!(true);
            v["more"] = json!(ADDING.with(|a| !a.borrow().queue.is_empty()));
            v
        }
        Some(Got::Read(path, Ok(package))) => {
            let key = ASKED.with(|n| {
                n.set(n.get() + 1);
                n.get()
            });
            let mut v = told(&package.ext);
            v["key"] = json!(key);
            v["from"] = json!(path.display().to_string());
            // Nobody vouches for the id a package gives itself: say whose place it would take.
            v["over"] = json!(held::all().iter().find(|h| h.kept && h.ext.id.eq_ignore_ascii_case(&package.ext.id)).map(|h| format!("{} {}", says::plain(&h.ext.name, 75), says::plain(&h.ext.version, 30))));
            ADDING.with(|a| a.borrow_mut().asked = Some((key, package)));
            json!({ "ask": v })
        }
    }
}

/// Why a package was not taken, for somebody who did not make it.
fn reason(why: &str) -> String {
    let known = [
        ("not a valid zip archive", "The file is damaged, or is not an extension."),
        ("truncated crx header", "The file is damaged, or is not an extension."),
        ("cannot unpack", "The file is damaged."),
        ("too large", "It is larger than an extension may be."),
        ("unsafe path", "It has files that would lie outside its own folder, and is not safe."),
        ("has no manifest.json", "It is not an extension: it has no manifest.json."),
        ("is not supported", "It is made for another version of extensions than 2 and 3, which Swish has."),
    ];
    match known.iter().find(|k| why.contains(k.0)) {
        Some(k) => k.1.to_string(),
        None => format!("It cannot be used: {}", says::plain(why, 200)),
    }
}

/// Answer what the page asks. `page` is the address of the page that asks: any but this one gets nothing.
pub fn ask(page: &Url, text: &str) -> String {
    let nothing = || "{}".to_string();
    if !OURS.with(Cell::get) || page.as_str() != ADDRESS || crate::apart::framed() {
        return nothing();
    }
    let Ok(v) = serde_json::from_str::<Value>(text) else { return nothing() };
    let (what, id) = (v["ask"].as_str().unwrap_or(""), v["id"].as_str().unwrap_or(""));
    let name = |id: &str| held::all().iter().find(|h| h.ext.id == id).map_or(id.to_string(), |h| says::plain(&h.ext.name, 75));
    // (What was dropped the user let go of here: reading it changes nothing.)
    let looks = matches!(what, "list" | "wait" | "no");
    if !looks && !crate::apart::lately() {
        return nothing();
    }
    let out = match what {
        "list" => list(""),
        "wait" => progress(),
        "switch" => {
            let on = v["on"] == json!(true);
            match held::switch(id, on) {
                Ok(()) => list(&format!("{} is {}. Pages that are open already change when you reload them.", name(id), if on { "on" } else { "off" })),
                Err(e) => list(&format!("That could not be done: {e}")),
            }
        }
        "remove" => {
            let gone = name(id);
            match held::remove(id) {
                Ok(true) => list(&format!("{gone} was removed, with what it had stored. Pages that are open already are rid of it when you reload them.")),
                Ok(false) => list(""),
                Err(e) => list(&format!("{gone} could not be removed: {e}")),
            }
        }
        "choose" => {
            choose(v["folder"] == json!(true));
            json!({ "waiting": true })
        }
        "path" => {
            let path = v["path"].as_str().unwrap_or("").trim().trim_matches('"');
            if path.is_empty() {
                return list("").to_string();
            }
            read(PathBuf::from(path));
            json!({ "waiting": true })
        }
        "yes" | "no" => {
            let asked = ADDING.with(|a| a.borrow_mut().asked.take()).filter(|a| v["key"] == json!(a.0));
            let mut out = match asked.filter(|_| what == "yes") {
                Some((_, package)) => match held::place(&package) {
                    Ok(e) => list(&format!("{} was added, and is on. Pages that are open already change when you reload them.", says::plain(&e.name, 75))),
                    Err(e) => list(&format!("It could not be added: {e}")),
                },
                None => list(""),
            };
            out["more"] = json!(ADDING.with(|a| !a.borrow().queue.is_empty()));
            out
        }
        _ => return nothing(),
    };
    out.to_string()
}

/// The page itself. There is nothing in it of what is installed: its script asks for that.
pub fn page() -> String {
    let mut nonce = [0u8; 16];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce);
    let nonce: String = nonce.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "<!DOCTYPE html><html lang=en><meta charset=utf-8><meta http-equiv=Content-Security-Policy content=\"default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'\"><title>Extensions</title>{}<script nonce={nonce}>{}</script>",
        include_str!("page.html"),
        include_str!("page.js")
    )
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
