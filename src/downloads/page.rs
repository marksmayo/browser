//! `about:downloads`: the files on their way and those that came, and how they are kept.
//!
//! The page asks the browser by way of `__swish`, and is answered under the same conditions as
//! `about:extensions` (see `ext::page`): the browser built it for this address, it is in no frame,
//! and for anything but looking the user has just pressed something on it. What files are called is
//! for others to say: the page writes it as text.
//!
//! A file that could do something when it is opened is opened only after a question that says so.

use super::list::{book, Book, Entry, How, State};
use super::run;
use super::{names, size, sys, Errand};
use crate::net::Resource;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use url::Url;

pub const ADDRESS: &str = "about:downloads";

thread_local! {
    /// The page of this thread is this one.
    static OURS: Cell<bool> = const { Cell::new(false) };
    /// The file the user is asked about, before it is opened.
    static SURE: RefCell<String> = const { RefCell::new(String::new()) };
    /// A folder being chosen.
    static FOLDER: RefCell<Option<Receiver<crate::shell::Chosen>>> = const { RefCell::new(None) };
}

// A test says beforehand what is chosen: nothing is ever opened in one.
#[cfg(test)]
thread_local!(pub(super) static CHOSEN: RefCell<crate::shell::Chosen> = const { RefCell::new(None) });

/// A page is about to be built for this address on this thread.
pub fn new_page(url: &Url) {
    OURS.with(|o| o.set(url.as_str() == ADDRESS && !crate::apart::framed()));
}

/// Is somebody seeing to this one, here or in another window?
pub(super) fn alive(e: &Entry) -> bool {
    book().job(&e.id).is_some() || e.temp.as_ref().is_some_and(|t| run::busy(t))
}

/// How long something takes, as people say it.
fn span(seconds: f64) -> String {
    match seconds.ceil() as u64 {
        s @ 0..=1 => format!("{} second", s.max(1)),
        s @ 2..=59 => format!("{s} seconds"),
        s @ 60..=3599 => format!("{} min", s.div_ceil(60)),
        s => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// One of the list, and what can be done with it.
fn row(e: &Entry, speed: f64, here: bool) -> Value {
    let went = if matches!(e.state, State::Cut | State::Cancelled) { e.url.is_some() } else { false };
    let whole = e.size.filter(|&s| s > 0);
    let much = match whole {
        Some(s) if e.state != State::Done => format!("{} of {}", size(e.got), size(s)),
        _ => size(e.got),
    };
    let there = e.state == State::Done && (cfg!(test) || e.path.exists());
    let (does, says): (&[&str], String) = match e.state {
        State::Going | State::Paused if !here => (&[], format!("{much} · in another window")),
        State::Going if whole == Some(e.got) => (&["cancel"], format!("{much} · waiting for a place")),
        State::Going => {
            let rest = whole.filter(|_| speed > 1.0).map(|s| format!(" · {} left", span((s - e.got.min(s)) as f64 / speed))).unwrap_or_default();
            let fast = if speed > 1.0 { format!(" · {}/s", size(speed as u64)) } else { String::new() };
            (&["pause", "cancel"], format!("{much}{fast}{rest}"))
        }
        State::Paused => (&["go", "cancel"], format!("{much} · paused")),
        State::Cut if went && e.got > 0 && !e.tag.is_empty() => (&["resume", "forget"], format!("{much} · {}", e.why)),
        State::Cut if went => (&["again", "forget"], format!("{much} · {}", e.why)),
        State::Cut => (&["forget"], format!("{much} · {}", e.why)),
        State::Cancelled if went => (&["again", "forget"], "cancelled".into()),
        State::Cancelled => (&["forget"], "cancelled".into()),
        State::Held => (&["fetch", "forget"], "the page wanted it, but you did not ask for it".into()),
        State::Done if there => (&["open", "show", "forget"], much),
        State::Done if e.url.is_some() => (&["again", "forget"], format!("{much} · no longer there")),
        State::Done => (&["forget"], format!("{much} · no longer there")),
    };
    let (date, time) = crate::places::day(e.at + crate::places::zone());
    json!({
        "id": e.id, "name": e.name, "state": e.state.name(), "does": does, "says": says, "when": format!("{date} {time}"),
        "from": e.from.chars().take(90).collect::<String>(),
        "part": whole.map(|s| (e.got as f64 / s as f64 * 1000.0).floor() / 10.0),
        // What Swish shows itself is a link.
        "at": Some(&e.path).filter(|_| there && names::ours(&e.name)).and_then(|p| Url::from_file_path(p).ok()).map(|u| u.to_string()),
    })
}

/// The list as it is now, the latest first. What was under way in a window that is gone without a word was cut off.
fn now(book: &Book) -> Vec<(Entry, f64, bool)> {
    let all = book.read().into_iter().rev();
    all.map(|mut e| match book.job(&e.id) {
        Some(j) => {
            let (e, speed) = j.now();
            (e, speed, true)
        }
        None => {
            if e.running() && !alive(&e) {
                e.state = State::Cut;
                e.why = super::CLOSED.into();
                e.got = e.temp.as_ref().and_then(|t| std::fs::metadata(t).ok()).map_or(0, |m| m.len());
            }
            (e, 0.0, false)
        }
    })
    .collect()
}

fn list(book: &Book, said: &str) -> Value {
    let rows: Vec<Value> = now(book).iter().map(|(e, speed, here)| row(e, *speed, *here)).collect();
    json!({ "list": rows, "said": said, "ask": book.how().ask, "folder": book.folder().map(|f| f.display().to_string()), "private": book.private() })
}

/// Fetch what a page wanted unasked, and let its site go on from now on.
fn fetch(book: &Arc<Book>, e: &Entry) -> Result<(), String> {
    let page = e.page.clone();
    page.iter().for_each(|p| book.free(p));
    let site = |o: &Entry| o.page.as_ref().map(Url::origin) == page.as_ref().map(Url::origin);
    let all: Vec<Entry> = book.read().into_iter().filter(|o| o.state == State::Held && (o.id == e.id || site(o))).collect();
    for o in all {
        let bytes = {
            let mut held = book.held.lock().unwrap();
            held.iter().position(|h| h.0 == o.id).map(|i| held.remove(i).1)
        };
        match bytes {
            Some(b) => {
                let r = Resource { bytes: Vec::new(), content_type: String::new(), url: Url::parse(&o.from).unwrap_or_else(|_| Url::parse("about:blank").unwrap()), status: 200, headers: vec![("content-length".into(), b.len().to_string())] };
                book.edit(|all| all.retain(|k| k.id != o.id));
                Errand { book: book.clone(), name: o.name.clone(), url: None, page: o.page.clone() }.begin(&r, Box::new(std::io::Cursor::new(b)))?;
            }
            None => drop(run::again(book, o)?),
        }
    }
    Ok(())
}

/// Open a file, if it is one that only shows something. Of any other the user is asked first.
fn open(e: &Entry, sure: bool) -> Value {
    if !names::harmless(&e.name) && !sure {
        SURE.with(|s| *s.borrow_mut() = e.id.clone());
        return json!({ "sure": { "id": e.id, "name": e.name, "from": e.from.chars().take(200).collect::<String>() } });
    }
    match sys::open(&e.path) {
        Ok(()) => json!({ "said": format!("{} is being opened", e.name) }),
        Err(why) => json!({ "said": format!("{} could not be opened: {why}", e.name) }),
    }
}

/// Have the user choose the folder files are kept in.
fn choose() {
    let (tx, rx) = channel();
    #[cfg(test)]
    let _ = tx.send(CHOSEN.with(|c| c.borrow_mut().take()));
    #[cfg(not(test))]
    let _ = std::thread::Builder::new().name("folder".into()).spawn(move || tx.send(crate::shell::choose_folder("Choose the folder for downloads")));
    FOLDER.with(|f| *f.borrow_mut() = Some(rx));
}

/// What came of that, if anything has.
fn chosen(book: &Book) -> Option<String> {
    let got = FOLDER.with(|f| match f.borrow().as_ref()?.try_recv() {
        Err(TryRecvError::Empty) => None,
        got => Some(got.ok()),
    })?;
    FOLDER.with(|f| *f.borrow_mut() = None);
    match got {
        Some(Some(Some(dir))) => {
            let said = format!("Files are kept in {} from now on", dir.display());
            book.set_how(How { folder: Some(dir), ..book.how() });
            Some(said)
        }
        Some(None) => Some("There is nothing on this system to choose a folder with".into()),
        _ => None,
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
    let book = book();
    if what == "list" {
        let said = chosen(&book);
        return list(&book, &said.unwrap_or_default()).to_string();
    }
    if !crate::apart::lately() {
        return nothing();
    }
    let found = now(&book).into_iter().find(|f| f.0.id == id).map(|f| f.0);
    let job = book.job(id);
    let mut said = String::new();
    let mut more = json!({});
    match (what, found) {
        ("pause", _) => job.iter().for_each(|j| j.pause()),
        ("go", _) => job.iter().for_each(|j| j.go()),
        ("cancel", _) => job.iter().for_each(|j| {
            j.cancel();
            let begun = std::time::Instant::now();
            while book.job(id).is_some() && begun.elapsed().as_millis() < 200 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }),
        ("resume" | "again", Some(e)) if job.is_none() && !alive(&e) && e.url.is_some() => {
            let e = if what == "again" { Entry { tag: String::new(), ..e } } else { e };
            said = run::again(&book, e).err().unwrap_or_default();
        }
        ("fetch", Some(e)) if e.state == State::Held => said = fetch(&book, &e).err().unwrap_or_default(),
        ("open", Some(e)) if e.state == State::Done => more = open(&e, false),
        ("yes", Some(e)) if e.state == State::Done && SURE.with(|s| std::mem::take(&mut *s.borrow_mut())) == id => more = open(&e, true),
        ("show", Some(e)) if e.state == State::Done => said = sys::show(&e.path).err().unwrap_or_default(),
        ("forget", Some(e)) if job.is_none() && !alive(&e) => {
            e.scrap();
            book.held.lock().unwrap().retain(|h| h.0 != e.id);
            book.edit(|all| all.retain(|o| o.id != e.id));
        }
        ("clear", _) => {
            book.held.lock().unwrap().clear();
            super::forget_since(i64::MIN);
        }
        ("asks", _) => book.set_how(How { ask: v["on"] == json!(true), ..book.how() }),
        ("folder", _) => choose(),
        _ => {}
    }
    let mut out = list(&book, &said);
    more.as_object().into_iter().flatten().for_each(|(k, v)| out[k] = v.clone());
    out.to_string()
}

/// The page itself. Its script asks for what it shows.
pub fn page() -> String {
    let nonce = crate::hoard::random_name();
    format!(
        "<!DOCTYPE html><html lang=en><meta charset=utf-8><meta http-equiv=Content-Security-Policy content=\"default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\"><title>Downloads</title>{}<script nonce={nonce}>{}</script>",
        include_str!("page.html"),
        include_str!("page.js")
    )
}
