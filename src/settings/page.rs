//! `about:settings`: where the user sees what can be set, and changes it.
//!
//! It is kept from everybody else as `about:extensions` is (see `ext::page`, which says why): what
//! it asks by way of `__swish` is answered only on the thread of a page that the browser built for
//! this very address, not in a frame, and for anything but looking only when the user has just
//! pressed a button or a key. Links and scripts of the web do not lead here (`ext::page::kept_from`),
//! and the policy of the page lets no script run but its own.

use super::{Kind, Setting, ALL, GROUPS};
use serde_json::{json, Value};
use std::cell::Cell;
use url::Url;

pub const ADDRESS: &str = "about:settings";

thread_local! {
    /// The page of this thread is this one.
    static OURS: Cell<bool> = const { Cell::new(false) };
}

/// A page is about to be built for this address on this thread.
pub fn new_page(url: &Url) {
    OURS.with(|o| o.set(url.as_str() == ADDRESS && !crate::apart::framed()));
}

/// An address without the password in it: what the command line or the environment says is shown, and that is not.
fn veiled(text: &str) -> String {
    match Url::parse(text) {
        Ok(mut u) if u.password().is_some() => {
            let _ = u.set_password(Some("***"));
            u.to_string()
        }
        _ => text.to_string(),
    }
}

fn shown(s: &Setting) -> Value {
    let given = super::given(s.id);
    let (kind, choices) = match &s.kind {
        Kind::Switch => ("switch", json!([])),
        Kind::Choice(list) => ("choice", json!(list)),
        Kind::Text(_) => ("text", json!([])),
    };
    let note = match &given {
        Some((_, by)) => format!("Set by {by} for this run, which goes before what is chosen here."),
        None if s.id == "proxy" && super::proxy().is_none() => crate::net::surroundings().map(|(p, k)| format!("In use now: {}, from {k} in the environment.", veiled(&p))).unwrap_or_default(),
        None => String::new(),
    };
    let value = given.as_ref().map_or_else(|| super::get(s.id), |g| veiled(&g.0));
    json!({
        "id": s.id, "group": s.group, "name": s.name, "about": s.about, "words": s.words, "kind": kind, "choices": choices, "value": value,
        "given": given.is_some(), "note": note, "with": s.with.map(|w| [w.0, w.1]),
    })
}

fn list(said: &str, bad: bool) -> Value {
    json!({ "list": ALL.iter().map(shown).collect::<Vec<_>>(), "groups": GROUPS, "private": crate::places::private(), "said": said, "bad": bad })
}

/// What is said of a setting that has been changed.
fn told(s: &Setting, word: &str) -> String {
    let now = match &s.kind {
        Kind::Switch => word.to_string(),
        Kind::Choice(list) => format!("\u{201c}{}\u{201d}", list.iter().find(|c| c.0 == word).map_or(word, |c| c.1)),
        Kind::Text(_) if word.is_empty() => "empty".into(),
        Kind::Text(_) => "changed".into(),
    };
    format!("{}: {now}. {}", s.name, s.after).trim_end().to_string()
}

/// Answer what the page asks. `page` is the address of the page that asks: any but this one gets nothing.
pub fn ask(page: &Url, text: &str) -> String {
    let nothing = || "{}".to_string();
    if !OURS.with(Cell::get) || page.as_str() != ADDRESS || crate::apart::framed() {
        return nothing();
    }
    let Ok(v) = serde_json::from_str::<Value>(text) else { return nothing() };
    let what = v["ask"].as_str().unwrap_or("");
    if what != "list" && !crate::apart::lately() {
        return nothing();
    }
    let out = match what {
        "list" => list("", false),
        "set" => {
            let Some(s) = v["id"].as_str().and_then(super::setting) else { return nothing() };
            // What the command line says cannot be changed from here.
            if super::given(s.id).is_some() {
                return list("", false).to_string();
            }
            match super::set(s.id, v["value"].as_str().unwrap_or("")) {
                Ok(word) => list(&told(s, &word), false),
                Err(why) => {
                    let mut out = list(&why, true);
                    out["of"] = json!(s.id);
                    out
                }
            }
        }
        "reset" => match super::reset() {
            Ok(()) => list("Every setting is as it was at first.", false),
            Err(why) => list(&why, true),
        },
        _ => return nothing(),
    };
    out.to_string()
}

/// The page itself. There is nothing in it of what is set: its script asks for that.
pub fn page() -> String {
    let mut nonce = [0u8; 16];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce);
    let nonce: String = nonce.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "<!DOCTYPE html><html lang=en><meta charset=utf-8><meta http-equiv=Content-Security-Policy content=\"default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\"><title>Settings</title>{}<script nonce={nonce}>{}</script>",
        include_str!("page.html"),
        include_str!("page.js")
    )
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
