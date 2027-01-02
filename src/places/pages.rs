//! The browser's own pages about places: `about:bookmarks`, `about:history`, and the part of a
//! new tab that shows the places gone to most.
//!
//! Each is a page like any other, with a script that asks the browser for what it shows and
//! tells it what to change. It does so through one function, `__swish`, which takes and gives
//! JSON, and which answers only these pages (and none of them when shown in a frame).

use super::port::{installed, Kept};
use super::store::{self, Node, Tree, DAY};
use serde_json::{json, Value};
use url::Url;

/// A colour for a site, picked from its name: the same as its badge on a tab.
pub fn site_rgb(host: &str) -> (u8, u8, u8) {
    const PALETTE: [(u8, u8, u8); 8] = [(255, 107, 53), (46, 134, 171), (87, 117, 144), (67, 170, 139), (144, 103, 198), (219, 84, 97), (232, 170, 20), (61, 90, 128)];
    let h = host.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    PALETTE[(h % 8) as usize]
}

fn badge(host: &str) -> String {
    let (r, g, b) = site_rgb(host);
    format!("#{r:02x}{g:02x}{b:02x}")
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];

/// The day a time falls on as people say it, by the clocks here: "Today - Thursday, 31 December 2026".
fn day_name(at: i64, now: i64) -> String {
    let zone = super::zone();
    let (days, today) = ((at + zone).div_euclid(DAY), (now + zone).div_euclid(DAY));
    let (date, _) = super::day(at + zone);
    let mut parts = date.split('-').map(|p| p.parse::<usize>().unwrap_or(1));
    let (y, m, d) = (parts.next().unwrap_or(1970), parts.next().unwrap_or(1), parts.next().unwrap_or(1));
    let long = format!("{}, {d} {} {y}", DAYS[days.rem_euclid(7) as usize], MONTHS[(m - 1).min(11)]);
    match today - days {
        0 => format!("Today - {long}"),
        1 => format!("Yesterday - {long}"),
        _ => long,
    }
}

/// When a day begins and ends, by the clocks here, for a time that falls on it.
fn day_ends(at: i64) -> (i64, i64) {
    let zone = super::zone();
    let from = (at + zone).div_euclid(DAY) * DAY - zone;
    (from, from + DAY - 1)
}

fn node_json(n: &Node) -> Value {
    let mut v = json!({ "id": n.id, "t": n.title, "d": super::day(n.added + super::zone()).0 });
    match &n.url {
        Some(u) => {
            v["u"] = json!(u);
            // The page shows a script as text, and never as a link that would run it there.
            if n.is_script() {
                v["s"] = json!(true);
            }
            if !n.tags.is_empty() {
                v["g"] = json!(n.tags);
            }
            if !n.keyword.is_empty() {
                v["k"] = json!(n.keyword);
            }
            let host = store::host_of(u);
            v["c"] = json!(badge(host));
            if let Some(i) = crate::favicon::data_url(u) {
                v["i"] = json!(i);
            }
        }
        None if n.rule => v["r"] = json!(true),
        None => v["kids"] = Value::Array(n.kids.iter().map(node_json).collect()),
    }
    v
}

fn tree_json(said: &str) -> Value {
    let found: Vec<&str> = installed(Kept::Bookmarks).iter().map(|f| f.name).collect();
    super::with(|s| json!({ "roots": [node_json(&s.tree.roots[0]), node_json(&s.tree.roots[1])], "undo": s.undo.len(), "clip": s.clip.0.len(), "said": said, "found": found }))
}

/// No more than this many pages are opened at once.
pub const AT_ONCE: usize = 40;

thread_local! {
    /// What the bookmarks page of this thread would have opened in tabs of their own.
    static OPENED: std::cell::RefCell<Vec<Url>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The page of this thread would have this opened in a new tab.
pub(crate) fn open(url: Url) {
    OPENED.with(|o| o.borrow_mut().push(url));
}

/// Take what the page of this thread would have opened in new tabs.
pub fn opened() -> Vec<Url> {
    OPENED.with(|o| std::mem::take(&mut *o.borrow_mut()))
}

/// The pages to open for bookmarks and folders chosen together: what is in a folder, but not in
/// the folders in it, and no scripts.
pub fn pages_of(t: &Tree, ids: &[u64]) -> Vec<String> {
    let mut out = Vec::new();
    for n in ids.iter().filter_map(|&id| t.find(id)) {
        let inside = n.kids.iter().filter(|k| k.is_mark());
        out.extend(inside.chain(Some(n)).filter(|k| !k.is_script()).filter_map(|k| k.url.clone()));
    }
    out
}

/// A place as a row or a tile shows it.
fn place_json(url: &str, title: &str) -> Value {
    let host = store::host_of(url);
    let mut v = json!({ "u": url, "t": title, "host": host, "c": badge(host) });
    if let Some(i) = crate::favicon::data_url(url) {
        v["i"] = json!(i);
    }
    v
}

fn ids(v: &Value) -> Vec<u64> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default()
}

/// Clear what was kept since a time, of the kinds named. Answers what was done, to be told.
pub fn clear(from: i64, kinds: &[&str]) -> String {
    let mut done = Vec::new();
    for kind in kinds {
        match *kind {
            "history" => {
                let before = super::with(|s| s.history.visits.len());
                super::forget_between(from, i64::MAX);
                let after = super::with(|s| s.history.visits.len());
                done.push(format!("{} visits forgotten", before - after));
            }
            "cookies" => done.push(format!("{} cookies forgotten", crate::cookies::forget_since(from))),
            "cache" => done.push(format!("{} files taken out of the cache", newer(&["cache"], from, true))),
            "storage" => done.push(format!("what {} sites stored forgotten", newer(&["storage", "databases"], from, false))),
            "downloads" => done.push(format!("{} downloads taken off the list", crate::downloads::forget_since(from))),
            _ => {}
        }
    }
    if done.is_empty() { "Nothing was chosen to clear".to_string() } else { format!("Done: {}.", done.join(", ")) }
}

/// Take out of folders of the profile what was written since a time. Answers how many things went.
fn newer(folders: &[&str], from: i64, nested: bool) -> usize {
    let Some(profile) = crate::ext::profile_dir() else { return 0 };
    let since = std::time::UNIX_EPOCH + std::time::Duration::from_secs(from.max(0) as u64);
    let is_new = |p: &std::path::Path| from <= 0 || std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t >= since);
    let mut gone = 0;
    // Never in a test: the folders are those of whoever runs it.
    if cfg!(test) {
        return 0;
    }
    for folder in folders {
        for entry in std::fs::read_dir(profile.join(folder)).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() && nested {
                for f in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                    if is_new(&f.path()) && std::fs::remove_file(f.path()).is_ok() {
                        gone += 1;
                    }
                }
            } else if is_new(&path) {
                let removed = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
                gone += removed.is_ok() as usize;
            }
        }
    }
    gone
}

/// What is to be brought in, as a page says it: the name of a browser or the path of a file.
fn picked(v: &Value, what: Kept) -> Option<(String, std::path::PathBuf)> {
    let from = v["from"].as_str().unwrap_or("");
    if from != "file" {
        return installed(what).into_iter().find(|f| f.name == from).map(|f| (f.name.to_string(), f.path));
    }
    let path = v["path"].as_str().unwrap_or("").trim().trim_matches('"');
    (!path.is_empty()).then(|| ("a file".to_string(), std::path::PathBuf::from(path)))
}

/// Answer what one of the browser's own pages asks. `page` is the page that asks: others get nothing.
pub fn ask(page: &Url, text: &str) -> String {
    if page.as_str() == crate::ext::page::ADDRESS {
        return crate::ext::page::ask(page, text);
    }
    if page.as_str() == crate::settings::page::ADDRESS {
        return crate::settings::page::ask(page, text);
    }
    if page.as_str() == crate::downloads::page::ADDRESS {
        return crate::downloads::page::ask(page, text);
    }
    let which = match page.as_str().split(['?', '#']).next().unwrap_or("") {
        "about:history" => 'h',
        "about:bookmarks" => 'b',
        "about:blank" => 'n',
        _ => return "{}".to_string(),
    };
    if crate::apart::framed() {
        return "{}".to_string();
    }
    let Ok(v) = serde_json::from_str::<Value>(text) else { return "{}".to_string() };
    let what = v["ask"].as_str().unwrap_or("");
    let text_of = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let now = crate::cookies::now();
    let out = match (which, what) {
        ('h', "history") => {
            super::refresh();
            let (skip, n) = (v["skip"].as_u64().unwrap_or(0) as usize, v["n"].as_u64().unwrap_or(150).min(1000) as usize);
            super::with(|s| {
                let (rows, more) = s.visits(&text_of("q"), skip, n);
                let zone = super::zone();
                let rows: Vec<Value> = rows
                    .iter()
                    .map(|r| {
                        let mut p = place_json(r.url, r.title);
                        let (from, to) = day_ends(r.at);
                        p["at"] = json!(r.at);
                        p["time"] = json!(super::day(r.at + zone).1);
                        p["day"] = json!(day_name(r.at, now));
                        p["from"] = json!(from);
                        p["to"] = json!(to);
                        p
                    })
                    .collect();
                json!({ "rows": rows, "more": more, "all": s.history.visits.len(), "private": super::private() })
            })
        }
        ('h', "forget") => {
            let which: Vec<(String, i64)> = v["which"].as_array().map(|a| a.iter().filter_map(|w| Some((w[0].as_str()?.to_string(), w[1].as_i64()?))).collect()).unwrap_or_default();
            super::with(|s| s.forget_visits(&which));
            super::forget_in_windows(super::session::Forget::Places(which.into_iter().map(|w| w.0).collect()));
            super::touch();
            json!({ "ok": true })
        }
        ('h', "forget_between") => {
            if let (Some(from), Some(to)) = (v["from"].as_i64(), v["to"].as_i64()) {
                super::forget_between(from, to);
            }
            json!({ "ok": true })
        }
        ('h', "found") => json!({ "found": installed(Kept::History).iter().map(|f| f.name).collect::<Vec<_>>(), "private": super::private() }),
        ('h', "import") => {
            let said = match picked(&v, Kept::History) {
                Some((name, path)) => super::bring_history(&path, &name),
                None => "Say which file: its whole path".to_string(),
            };
            json!({ "said": said })
        }
        ('h', "clear") => {
            let from = match v["range"].as_str().unwrap_or("") {
                "hour" => now - 3600,
                "day" => now - DAY,
                "week" => now - 7 * DAY,
                "month" => now - 28 * DAY,
                "all" => 0,
                _ => return "{}".to_string(),
            };
            let kinds: Vec<&str> = v["kinds"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            json!({ "said": clear(from, &kinds) })
        }
        ('b', "tree") => {
            super::refresh();
            tree_json("")
        }
        ('b', "add" | "edit" | "move" | "sort") => {
            let (title, url) = (text_of("title"), text_of("url"));
            // What is typed for an address is taken as the address field takes it.
            let url = (!url.trim().is_empty()).then(|| if Url::parse(url.trim()).is_ok_and(|u| u.scheme().len() > 1) { url.trim().to_string() } else { format!("https://{}", url.trim()) });
            let bad = url.as_deref().is_some_and(|u| !store::may_mark(u));
            let id = v["id"].as_u64().unwrap_or(0);
            let parent = v["parent"].as_u64().unwrap_or(super::OTHER);
            let which = ids(&v["ids"]);
            let (tags, keyword) = (v["tags"].as_str(), v["keyword"].as_str());
            let twice = url.as_deref().filter(|_| what == "add").and_then(|u| super::with(|s| s.tree.by_url(u).and_then(|n| s.tree.parent_of(n.id)).and_then(|p| s.tree.find(p.0)).map(|f| f.title.clone())));
            let done = if bad {
                None
            } else {
                super::change(|t, now| match what {
                    "add" | "edit" => {
                        let id = if what == "add" { t.add(parent, None, &title, url.as_deref(), now) } else { t.edit(id, Some(&title), url.as_deref()).then_some(id) };
                        if let (Some(id), Some(tags), Some(keyword)) = (id, tags, keyword) {
                            t.tag(id, tags);
                            t.set_keyword(id, keyword);
                        }
                        id.is_some()
                    }
                    "sort" => t.sort(id, v["by"].as_str().unwrap_or("name")),
                    _ => {
                        // Each after the one before it, from the place asked for.
                        let mut at = v["at"].as_u64().map_or(usize::MAX, |a| a as usize);
                        let mut any = false;
                        for &id in &which {
                            let before = t.parent_of(id);
                            if t.move_to(id, parent, at) {
                                any = true;
                                // One that came from further up in the same folder leaves the place where it was.
                                let stays = before.is_some_and(|(p, i)| p == parent && i < at);
                                at = if stays || at == usize::MAX { at } else { at + 1 };
                            }
                        }
                        any
                    }
                })
            };
            let said = match done {
                _ if bad => "That is not an address that can be a bookmark".to_string(),
                Some(true) if url.as_deref().is_some_and(store::is_script) && keyword.is_some_and(|k| !k.trim().is_empty()) => "A script is run by choosing it, so it has no keyword".to_string(),
                Some(true) => twice.map(|f| format!("That address is in \u{201c}{f}\u{201d} already: there are two of it now")).unwrap_or_default(),
                Some(false) => "That could not be done".to_string(),
                None => "The bookmarks could not be changed".to_string(),
            };
            tree_json(&said)
        }
        ('b', "divide") => {
            let (parent, at) = (v["parent"].as_u64().unwrap_or(super::OTHER), v["at"].as_u64().map(|a| a as usize));
            super::change(|t, now| t.divide(parent, at, now));
            tree_json("")
        }
        ('b', "remove") => {
            let which = ids(&v["ids"]);
            let n = super::with(|s| s.remove(&which));
            super::touch();
            tree_json(&if n == 0 { String::new() } else { format!("{n} taken out: Undo puts back") })
        }
        ('b', "undo") => {
            super::with(|s| s.put_back());
            super::touch();
            tree_json("")
        }
        ('b', "copy" | "cut") => {
            let text = super::copy(&ids(&v["ids"]), what == "cut");
            crate::interact::copy(&mut String::new(), &text);
            tree_json("")
        }
        ('b', "paste") => {
            super::paste(v["parent"].as_u64().unwrap_or(super::OTHER), v["at"].as_u64().map(|a| a as usize));
            tree_json("")
        }
        ('b', "open") => {
            let urls = super::with(|s| pages_of(&s.tree, &ids(&v["ids"])));
            let said = match urls.len() {
                0 => "There is no page to open there".to_string(),
                n if n > AT_ONCE => format!("The first {AT_ONCE} of {n} were opened"),
                _ => String::new(),
            };
            OPENED.with(|o| o.borrow_mut().extend(urls.iter().take(AT_ONCE).filter_map(|u| Url::parse(u).ok())));
            tree_json(&said)
        }
        ('b', "choose") => {
            super::choose();
            let mut out = tree_json("");
            out["waiting"] = json!(true);
            out
        }
        ('b', "chosen") => match super::chosen() {
            None => json!({ "waiting": true }),
            Some(Some(Some(path))) => tree_json(&bring_in(&path, "a file")),
            Some(Some(None)) => tree_json(""),
            Some(None) => {
                let mut out = tree_json("There is no file chooser here: type the path of the file");
                out["none"] = json!(true);
                out
            }
        },
        ('b', "import") => {
            let said = match picked(&v, Kept::Bookmarks) {
                Some((name, path)) => bring_in(&path, &name),
                None => "Say which file: its whole path".to_string(),
            };
            tree_json(&said)
        }
        ('b', "export") => {
            let said = match export() {
                Ok(path) => format!("Written to {}", path.display()),
                Err(e) => e,
            };
            tree_json(&said)
        }
        ('n', "newtab") => match super::peek(|s| {
            let top: Vec<Value> = s.top(8, now).iter().map(|(u, t)| place_json(u, t)).collect();
            let bar: Vec<Value> = s.tree.roots[0].kids.iter().filter(|k| k.is_mark() && !k.is_script()).take(12).map(|k| place_json(k.url.as_deref().unwrap_or(""), k.label())).collect();
            json!({ "ready": true, "top": top, "bar": bar })
        }) {
            Some(v) => v,
            None => json!({ "ready": false }),
        },
        ('n', "hide") => {
            let url = text_of("url");
            super::change(|t, _| {
                if !t.hidden.contains(&url) {
                    t.hidden.push(url);
                    let over = t.hidden.len().saturating_sub(500);
                    t.hidden.drain(..over);
                }
            });
            json!({ "ok": true })
        }
        _ => json!({}),
    };
    out.to_string()
}

/// Read bookmarks from a file of another browser and put them among ours. Answers what to tell the user.
pub fn bring_in(path: &std::path::Path, from: &str) -> String {
    match super::port::read_file(path) {
        Ok(mut read) => {
            let scripts = read.scripts();
            for (url, icon) in std::mem::take(&mut read.icons) {
                crate::favicon::adopt(&url, &icon);
            }
            match super::change(|t, now| super::port::bring_in(t, read, from, now)) {
                Some(0) => format!("There are no bookmarks in {}", path.display()),
                Some(n) if scripts > 0 => format!("{n} bookmarks came in from {from}, {scripts} of them scripts: one runs only when you choose it, in the page on show"),
                Some(n) => format!("{n} bookmarks came in from {from}"),
                None => "The bookmarks could not be changed".to_string(),
            }
        }
        Err(e) => e,
    }
}

/// Write the bookmarks to a file in the Downloads folder, as every browser reads them. Answers where.
pub fn export() -> Result<std::path::PathBuf, String> {
    let html = super::with(|s| super::port::to_html(&s.tree, &|url| crate::favicon::data_url(url)));
    let (date, _) = super::day(crate::cookies::now() + super::zone());
    let kept = crate::downloads::save(&format!("bookmarks-{date}.html"), html.as_bytes(), &Url::parse("about:bookmarks").unwrap())?;
    Ok(kept.path)
}

const LOOK: &str = "<style>body{font-family:sans-serif;margin:0 auto;max-width:900px;padding:30px 24px 60px;background:#f8f7f3;color:#1b1d26;font-size:14px}\
h1{font-size:28px;margin:0}h2{font-size:13px;color:#7c7d84;margin:26px 0 6px;font-weight:normal;display:flex;align-items:center}h2 span{flex:1}\
.top{display:flex;align-items:center;gap:16px;margin-bottom:18px}.top input{flex:1;font-size:15px;padding:8px 12px;border:1px solid #dddad2;border-radius:18px;background:#fff}\
button{font:inherit;font-size:13px;padding:6px 12px;border:1px solid #dddad2;border-radius:7px;background:#fff;color:#1b1d26;cursor:pointer}button:hover{background:#ebe9e3}\
button.go{background:#ff6b35;border-color:#ff6b35;color:#fff}button.on{background:#1b1d26;border-color:#1b1d26;color:#fff}\
h2 button,.x,.acts button{border:none;background:none;color:#7c7d84;padding:3px 8px}.x{font-size:16px}\
.p{display:flex;align-items:center;gap:10px;padding:6px 8px;border-radius:8px}.p:hover{background:#ebe9e3}\
.p a,.p .name{flex:0 1 auto;min-width:0;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;text-decoration:none;color:#1b1d26;font-size:14px;cursor:pointer}\
.p small{flex:1 1 0;min-width:0;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;color:#7c7d84;font-size:12px}\
.p time{flex:none;color:#7c7d84;font-size:12px;width:38px}.p .date{width:76px}\
.ic{flex:none;width:16px;height:16px;border-radius:4px;color:#fff;font-size:10px;font-weight:bold;line-height:16px;text-align:center}img.ic{border-radius:3px}\
.fo{flex:none;width:16px;height:12px;border-radius:2px;background:#e8aa14;margin-top:2px}\
.none{color:#7c7d84;margin:26px 0}.off{display:none!important}\
.panel{background:#fff;border:1px solid #dddad2;border-radius:10px;padding:16px 18px;margin:0 0 18px}.panel label{display:block;margin:8px 0}.panel b{display:block;margin-bottom:10px;font-size:15px}\
.panel .ranges{display:flex;gap:6px;flex-wrap:wrap;margin-bottom:8px}.panel .row{display:flex;gap:8px;align-items:center;margin-top:12px}.panel input[type=text]{flex:1;font-size:14px;padding:6px 10px;border:1px solid #dddad2;border-radius:7px}\
.sel{display:flex;align-items:center;gap:10px;background:#ffdfcf;border-radius:8px;padding:8px 12px;margin-bottom:12px}.sel span{flex:1}\
.tools{display:flex;gap:8px;flex-wrap:wrap;margin-bottom:14px}.cols{display:flex;gap:18px;align-items:flex-start}\
#tree{flex:none;width:230px}#list{flex:1;min-width:0}.f{display:flex;align-items:center;gap:8px;padding:6px 8px;border-radius:8px;cursor:pointer;white-space:nowrap;overflow:hidden}\
.f:hover{background:#ebe9e3}.f.on{background:#1b1d26;color:#fff}.f i{font-style:normal;color:#7c7d84;font-size:12px;margin-left:auto}.f.on i{color:#acb1c0}\
.acts{flex:none;display:flex}.line{flex:1;height:1px;background:#bab9b4}.js{background:#1b1d26}.tag,.key,.script{flex:none;font-size:11px;padding:1px 7px;border-radius:9px;background:#e4e8ec;color:#3d5a80;cursor:pointer}.key{border-radius:4px;background:#fff;border:1px solid #dddad2;cursor:default}\
.script{background:#1b1d26;color:#fff;cursor:default}.p small.site{cursor:pointer}.p small.site:hover{text-decoration:underline}.hand{box-shadow:inset 0 0 0 1px #ff6b35}.into{background:#ffdfcf!important;color:#1b1d26!important}\
#mark,#ghost{position:fixed;pointer-events:none}#mark{height:2px;background:#ff6b35}#ghost{background:#1b1d26;color:#fff;font-size:12px;padding:4px 9px;border-radius:7px;max-width:240px;overflow:hidden;white-space:nowrap}#list{min-height:120px}#said{color:#7c7d84;min-height:18px;margin:0 0 10px}\
@media (max-width:640px){.cols{display:block}#tree{width:auto;margin-bottom:14px}.p small{display:none}.p a,.p .name{flex:1}}</style>";

/// What both pages' scripts begin with: asking the browser, and writing text into markup.
const COMMON: &str = "var B=function(o){return JSON.parse(__swish(JSON.stringify(o)))};\
var $=function(id){return document.getElementById(id)};\
function esc(s){return String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/\"/g,'&quot;')}\
function icon(v){if(v.i)return '<img class=ic src=\"'+v.i+'\" alt=\"\">';var h=v.host||v.u.replace(/^[a-z]+:\\/+(www\\.)?/,'');\
return '<span class=ic style=\"background:'+v.c+'\">'+esc(h.charAt(0).toUpperCase())+'</span>'}\
function show(el,on){el.className=el.className.replace(/ ?off/g,'')+(on?'':' off')}\
function doing(e){var t=e.target;while(t&&t.getAttribute&&!t.getAttribute('data-do'))t=t.parentNode;return t&&t.getAttribute?t:null}\
function rowOf(t){while(t&&t.className!==undefined&&!/(^| )p( |$)/.test(t.className))t=t.parentNode;return t&&t.className!==undefined?t:null}";

/// The `about:history` page: a day at a time, the latest first, looked through as one types.
pub fn history() -> String {
    const BODY: &str = "<div class=top><h1>History</h1><input id=q type=search placeholder='Search history' autofocus><button data-do=port>Import&hellip;</button><button data-do=clear>Clear browsing data&hellip;</button></div>\
<div id=port class='panel off'><b>Import history</b><div id=found></div><div class=row><small>The other browser's history is read and not changed. Visits that are here already are not added twice.</small></div>\
<div class=row><input type=text id=path placeholder='Or the path of a file: a History, a places.sqlite, a History.db'><button data-do=importfile>Import the file</button><button data-do=port>Close</button></div></div>\
<div id=clear class='panel off'><b>Clear browsing data</b><div class=ranges id=ranges>\
<button data-do=range data-range=hour class=on>Last hour</button><button data-do=range data-range=day>Last 24 hours</button><button data-do=range data-range=week>Last 7 days</button>\
<button data-do=range data-range=month>Last 4 weeks</button><button data-do=range data-range=all>All time</button></div>\
<label><input type=checkbox id=k_history checked> Browsing history</label>\
<label><input type=checkbox id=k_cookies> Cookies (this signs you out of most sites)</label>\
<label><input type=checkbox id=k_cache> Files kept from the web (the cache)</label>\
<label><input type=checkbox id=k_storage> What sites stored here (local storage and databases)</label>\
<label><input type=checkbox id=k_downloads> The list of downloads (the files stay)</label>\
<div class=row><button class=go data-do=doclear>Clear data</button><button data-do=clear>Close</button></div></div>\
<p id=said></p>\
<div id=sel class='sel off'><span id=seln></span><button data-do=delsel>Delete</button><button data-do=nosel>Cancel</button></div>\
<div id=list></div><p id=more class=off><button data-do=more>Show more</button></p><p id=none class='none off'></p>";
    const SCRIPT: &str = "var q=$('q'),list=$('list'),shown=0,more=false,lastDay='',range='hour',busy=false,from=null;\
function picks(){var a=[],c=list.querySelectorAll('.pick');for(var i=0;i<c.length;i++)if(c[i].checked)a.push(c[i].parentNode);return a}\
function sel(){var n=picks().length;show($('sel'),n>0);$('seln').textContent=n+' selected'}\
function reach(to,on){var c=list.querySelectorAll('.pick'),a=-1,b=-1;for(var i=0;i<c.length;i++){if(c[i]==from)a=i;if(c[i]==to)b=i}\
if(on&&a>=0)for(var i=Math.min(a,b);i<=Math.max(a,b);i++)if(c[i]!=to)c[i].checked=from.checked;from=to}\
function load(reset){if(reset){shown=0;lastDay='';list.innerHTML='';sel()}\
var r=B({ask:'history',q:q.value,skip:shown,n:150}),h='';\
for(var i=0;i<r.rows.length;i++){var v=r.rows[i];\
if(v.day!=lastDay){lastDay=v.day;h+='<h2><span>'+esc(v.day)+'</span>'+(q.value?'':'<button data-do=day data-from='+v.from+' data-to='+v.to+'>Delete this day</button>')+'</h2>'}\
h+='<div class=p data-u=\"'+esc(v.u)+'\" data-at='+v.at+'><input type=checkbox class=pick><time>'+v.time+'</time>'+icon(v)+'<a href=\"'+esc(v.u)+'\">'+esc(v.t||v.u)+'</a><small class=site data-do=site title=\"More from this site\">'+esc(v.host)+'</small><button class=x data-do=del title=\"Remove from history\">&times;</button></div>'}\
list.insertAdjacentHTML('beforeend',h);shown+=r.rows.length;more=r.more;show($('more'),more);\
var none=$('none');show(none,shown==0);\
none.textContent=q.value?'Nothing in the history matches.':r.private?'A private window adds nothing here.':'Nowhere yet. Pages you go to are listed here, for ninety days.'}\
function port(on){show($('port'),on);if(!on)return;var r=B({ask:'found'}),h='';for(var i=0;i<r.found.length;i++)h+='<button data-do=import data-from=\"'+esc(r.found[i])+'\">Import from '+esc(r.found[i])+'</button> ';$('found').innerHTML=h||'No browser was found here whose history can be read.'}\
function bring(o){o.ask='import';$('said').textContent=B(o).said||'';load(true)}\
function near(){if(more&&!busy&&window.innerHeight+window.scrollY>document.documentElement.scrollHeight-700){busy=true;load(false);busy=false}}\
q.addEventListener('input',function(){load(true)});\
window.addEventListener('scroll',near);\
list.addEventListener('change',sel);\
document.addEventListener('click',function(e){var t=doing(e);if(!t){if(e.target.className=='pick')reach(e.target,e.shiftKey);setTimeout(sel,0);return}var what=t.getAttribute('data-do'),row=rowOf(t);\
if(what=='more')load(false);\
else if(what=='site'){q.value=t.textContent;load(true)}\
else if(what=='del'&&row){B({ask:'forget',which:[[row.getAttribute('data-u'),+row.getAttribute('data-at')]]});load(true)}\
else if(what=='delsel'){var p=picks(),w=[];for(var i=0;i<p.length;i++)w.push([p[i].getAttribute('data-u'),+p[i].getAttribute('data-at')]);B({ask:'forget',which:w});load(true)}\
else if(what=='nosel'){var p=picks();for(var i=0;i<p.length;i++)p[i].firstChild.checked=false;sel()}\
else if(what=='day'){B({ask:'forget_between',from:+t.getAttribute('data-from'),to:+t.getAttribute('data-to')});load(true)}\
else if(what=='port')port(/off/.test($('port').className));\
else if(what=='import')bring({from:t.getAttribute('data-from')});\
else if(what=='importfile')bring({from:'file',path:$('path').value});\
else if(what=='clear'){var c=$('clear');show(c,/off/.test(c.className))}\
else if(what=='range'){range=t.getAttribute('data-range');var b=$('ranges').childNodes;for(var i=0;i<b.length;i++)b[i].className=b[i]==t?'on':''}\
else if(what=='doclear'){var k=[],all=['history','cookies','cache','storage','downloads'];for(var i=0;i<all.length;i++)if($('k_'+all[i]).checked)k.push(all[i]);\
var r=B({ask:'clear',range:range,kinds:k});$('said').textContent=r.said||'';show($('clear'),false);load(true)}});\
load(true);if(location.hash=='#clear')show($('clear'),true);if(location.hash=='#port')port(true);";
    format!("<!DOCTYPE html><title>History</title>{LOOK}{BODY}<script>{COMMON}{SCRIPT}</script>")
}

/// The `about:bookmarks` page: the folders at one side, what the chosen one holds at the other.
pub fn bookmarks() -> String {
    const BODY: &str = "<div class=top><h1>Bookmarks</h1><input id=q type=search placeholder='Search bookmarks' autofocus></div>\
<div class=tools><button data-do=newmark>Add bookmark</button><button data-do=newfolder>New folder</button><button data-do=divide>Add separator</button><button data-do=sort>Sort by name</button><button data-do=sort data-by=date>Sort by date</button><button data-do=openall>Open all in tabs</button>\
<button data-do=paste id=paste class=off>Paste</button><button data-do=undo id=undo class=off>Undo delete</button><button data-do=port>Import and export&hellip;</button></div>\
<div id=port class='panel off'><b>Import and export</b><div id=found></div>\
<div class=row><button data-do=choose>Choose a file to import&hellip;</button></div>\
<div class=row><input type=text id=path placeholder='Or the path of one: an exported .html, a Bookmarks file, a .jsonlz4 backup, a places.sqlite, a Bookmarks.plist'><button data-do=importfile>Import the file</button></div>\
<div class=row><button data-do=export>Export to an HTML file in Downloads</button><button data-do=port>Close</button></div></div>\
<div id=form class='panel off'><b id=formt></b><div class=row><input type=text id=ft placeholder=Name></div><div class=row id=fur><input type=text id=fu placeholder='Address (with %s where words after the keyword go)'></div>\
<div class=row id=fgr><input type=text id=fg placeholder='Tags, with commas between them'><input type=text id=fk placeholder='Keyword for the address field'></div>\
<div class=row><button class=go data-do=save>Save</button><button data-do=nosave>Cancel</button></div></div>\
<p id=said></p>\
<div id=sel class='sel off'><span id=seln></span><button data-do=opensel>Open in tabs</button><button data-do=cutsel>Cut</button><button data-do=copysel>Copy</button><button data-do=move id=moveb>Move to&hellip;</button><button data-do=delsel>Delete</button><button data-do=nosel>Cancel</button></div>\
<div class=cols><div id=tree></div><div id=list></div></div><div id=mark class=off></div><div id=ghost class=off></div>";
    const SCRIPT: &str = include_str!("marks.js");
    format!("<!DOCTYPE html><title>Bookmarks</title>{LOOK}{BODY}<script>{COMMON}\n{SCRIPT}</script>")
}

/// What a new tab adds to its page: the places gone to most, each to be taken off, and the
/// bookmarks of the bar. It asks only once the store has been read, so the page is not kept waiting.
pub const NEW_TAB: &str = "<style>#tiles{display:flex;flex-wrap:wrap;justify-content:center;gap:14px;max-width:720px;margin:0 auto 34px}\
.tile{position:relative;width:112px;padding:16px 6px 12px;border-radius:12px;text-decoration:none;color:#1b1d26;font-size:12px;background:#fff;border:1px solid #e6e3dc}.tile:hover{background:#ebe9e3}\
.tile b{display:block;width:40px;height:40px;margin:0 auto 10px;border-radius:10px;color:#fff;font-size:20px;line-height:40px}.tile img{display:block;width:32px;height:32px;margin:4px auto 14px}\
.tile span{display:block;overflow:hidden;white-space:nowrap;text-overflow:ellipsis}.tile i{position:absolute;top:2px;right:6px;font-style:normal;color:#bab9b4;font-size:15px;cursor:pointer}.tile i:hover{color:#1b1d26}\
#marks{max-width:720px;margin:0 auto 30px;font-size:13px}#marks a{display:inline-block;margin:3px 8px;color:#55565e;text-decoration:none}#marks a:hover{color:#1b1d26;text-decoration:underline}</style>\
<div id=tiles></div><div id=marks></div><script>(function(){if(typeof __swish!='function')return;\
function esc(s){return String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/\"/g,'&quot;')}\
function fill(){var r=JSON.parse(__swish(JSON.stringify({ask:'newtab'})));if(!r.ready){setTimeout(fill,40);return}var h='';\
for(var i=0;i<r.top.length;i++){var v=r.top[i];h+='<a class=tile href=\"'+esc(v.u)+'\" title=\"'+esc(v.u)+'\">'+(v.i?'<img src=\"'+v.i+'\" alt=\"\">':'<b style=\"background:'+v.c+'\">'+esc(v.host.charAt(0).toUpperCase())+'</b>')\
+'<span>'+esc(v.t||v.host)+'</span><i data-hide=\"'+esc(v.u)+'\" title=\"Do not show this here\">&times;</i></a>'}\
document.getElementById('tiles').innerHTML=h;h='';\
for(var i=0;i<r.bar.length;i++)h+='<a href=\"'+esc(r.bar[i].u)+'\">'+esc(r.bar[i].t)+'</a>';document.getElementById('marks').innerHTML=h}\
document.addEventListener('click',function(e){var u=e.target&&e.target.getAttribute&&e.target.getAttribute('data-hide');if(u){e.preventDefault();__swish(JSON.stringify({ask:'hide',url:u}));fill()}});\
fill()})()</script>";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::Fonts;
    use crate::net::Net;
    use crate::page::Page;

    struct Shown {
        page: Page,
        net: Net,
        fonts: Fonts,
        at: (f32, f32),
    }

    use crate::interact::{CTRL, SHIFT};

    impl Shown {
        fn of(address: &str, html: &str) -> Shown {
            let (mut net, mut fonts) = (Net::default(), Fonts::new());
            let page = Page::build(&Url::parse(address).unwrap(), html, &mut net, &mut fonts, 1000.0, 700.0, true);
            Shown { page, net, fonts, at: (0.0, 0.0) }
        }

        fn ask(&mut self, code: &str) -> String {
            self.page.ask(code, &mut self.net, &mut self.fonts)
        }

        /// Press the main button in the middle of the first element a selector finds.
        fn click(&mut self, selector: &str) {
            self.page.layout(&mut self.net, &mut self.fonts, 1000.0, 700.0);
            let at = self.ask(&format!("(function(){{var r=document.querySelector({selector:?}).getBoundingClientRect();return (r.left+r.width/2)+','+(r.top+r.height/2)}})()"));
            let (x, y) = at.split_once(',').unwrap_or_else(|| panic!("nothing is shown for {selector}: {at}"));
            let (x, y): (f32, f32) = (x.parse().unwrap(), y.parse().unwrap());
            self.page.pointer_down(&mut self.net, &mut self.fonts, x, y, 1);
            self.page.pointer_up(&mut self.net, &mut self.fonts, x, y, 1);
        }

        /// Move the button that is down, or the pointer, as far as the middle of another element, or as far down it as `part` says.
        fn drag(&mut self, from: &str, to: &str, part: f32) {
            self.page.layout(&mut self.net, &mut self.fonts, 1000.0, 700.0);
            let mut place = |sel: &str, part: f32| {
                let at = self.ask(&format!("(function(){{var r=document.querySelector({sel:?}).getBoundingClientRect();return (r.left+60)+','+(r.top+r.height*{part})}})()"));
                let (x, y) = at.split_once(',').unwrap_or_else(|| panic!("nothing is shown for {sel}: {at}"));
                (x.parse::<f32>().unwrap(), y.parse::<f32>().unwrap())
            };
            let (a, b) = (place(from, 0.5), place(to, part));
            self.page.pointer_down(&mut self.net, &mut self.fonts, a.0, a.1, 1);
            for (x, y) in [((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), b] {
                self.page.pointer_move(&mut self.net, &mut self.fonts, x, y);
            }
            self.at = b;
        }

        fn let_go(&mut self) {
            let (x, y) = self.at;
            self.page.pointer_up(&mut self.net, &mut self.fonts, x, y, 1);
        }

        fn run(&mut self, code: &str) {
            self.page.js_eval(code, &mut self.net, &mut self.fonts);
        }

        /// The keys held from here on.
        fn hold(&mut self, mods: u32) {
            self.page.key(&mut self.net, &mut self.fonts, "Shift", "", mods, mods != 0);
        }

        /// Press a key with others held.
        fn key(&mut self, name: &str, mods: u32) {
            self.page.key(&mut self.net, &mut self.fonts, name, "", mods, true);
            self.page.key(&mut self.net, &mut self.fonts, name, "", mods, false);
        }

        fn type_in(&mut self, id: &str, text: &str) {
            self.page.js_eval(&format!("var f=document.getElementById({id:?});f.value={text:?};f.dispatchEvent(new Event('input',{{bubbles:true}}))"), &mut self.net, &mut self.fonts);
        }

        fn count(&mut self, selector: &str) -> usize {
            self.ask(&format!("document.querySelectorAll({selector:?}).length")).parse().unwrap()
        }

        fn text(&mut self, selector: &str) -> String {
            self.ask(&format!("Array.prototype.map.call(document.querySelectorAll({selector:?}),function(e){{return e.textContent}}).join('|')"))
        }
    }

    fn visits(lines: &[(&str, &str, i64)]) {
        let now = crate::cookies::now();
        let mut text = String::new();
        for (url, title, ago) in lines {
            text.push_str(&format!("V\t{}\tl\t{url}\n", now - ago));
            if !title.is_empty() {
                text.push_str(&format!("T\t{url}\t{title}\n"));
            }
        }
        store::append(&crate::places::test_dir(), &text).unwrap();
        crate::places::with(|s| s.catch_up());
    }

    #[test]
    fn the_history_page_lists_days_and_is_looked_through_and_cleared() {
        crate::places::reset();
        visits(&[("https://old.example/a", "Old <b>page</b>", 3 * DAY + 50), ("https://mid.example/b", "Middle", DAY + 40), ("https://new.example/c", "Newest & best", 30), ("https://new.example/d", "", 20)]);
        let mut p = Shown::of("about:history", &history());
        assert_eq!(p.count(".p"), 4);
        assert_eq!(p.text(".p a"), "https://new.example/d|Newest & best|Middle|Old <b>page</b>", "the latest first; a page without a title goes by its address");
        let days = p.text("h2 span");
        assert!(days.starts_with("Today - ") && days.contains("|Yesterday - ") && days.split('|').count() == 3, "{days}");
        assert_eq!(p.text(".p small"), "new.example|new.example|mid.example|old.example");
        // Typing looks through titles and addresses at once.
        p.type_in("q", "MID");
        assert_eq!(p.text(".p a"), "Middle");
        p.type_in("q", "nothing such");
        assert_eq!((p.count(".p"), p.text("#none")), (0, "Nothing in the history matches.".to_string()));
        p.type_in("q", "");
        assert_eq!(p.count(".p"), 4);
        // The cross of a row forgets that visit.
        p.click(".p .x");
        assert_eq!(p.text(".p a"), "Newest & best|Middle|Old <b>page</b>");
        // Several are chosen and forgotten together.
        p.click(".p:nth-of-type(2) .pick");
        p.click(".p:last-of-type .pick");
        assert_eq!(p.text("#seln"), "2 selected");
        p.click("[data-do=delsel]");
        assert_eq!(p.text(".p a"), "Newest & best");
        assert_eq!(crate::places::with(|s| s.history.visits.len()), 1);
        // With Shift a whole stretch is chosen, from the row pressed last, and let go of again.
        visits(&[("https://r.example/1", "", 9), ("https://r.example/2", "", 8), ("https://r.example/3", "", 7), ("https://r.example/4", "", 6)]);
        p.run("load(true)");
        p.click(".p:nth-of-type(1) .pick");
        p.hold(SHIFT);
        p.click(".p:nth-of-type(3) .pick");
        p.hold(0);
        assert_eq!((p.text("#seln"), p.count(".pick:checked")), ("3 selected".to_string(), 3));
        p.click("[data-do=delsel]");
        assert_eq!(p.text(".p a"), "https://r.example/1|Newest & best");
        // The name of a site looks for more from it.
        p.click(".p:nth-of-type(1) small");
        assert_eq!((p.ask("$('q').value"), p.text(".p a")), ("r.example".to_string(), "https://r.example/1".to_string()));
        p.click(".p .x");
        p.type_in("q", "");
        // Clearing: the kinds chosen, since the time chosen.
        visits(&[("https://week.example/", "A week ago", 6 * DAY)]);
        p.click("[data-do=clear]");
        assert_eq!(p.ask("document.getElementById('clear').className"), "panel");
        p.click("[data-range=day]");
        p.click("[data-do=doclear]");
        assert_eq!(p.text(".p a"), "A week ago");
        assert!(p.text("#said").contains("1 visits forgotten"), "{}", p.text("#said"));
        p.click("[data-do=clear]");
        p.click("[data-range=all]");
        p.click("[data-do=doclear]");
        assert_eq!((p.count(".p"), crate::places::with(|s| s.history.visits.len())), (0, 0));
        assert!(p.text("#none").starts_with("Nowhere yet"));
    }

    #[test]
    fn a_long_history_comes_a_part_at_a_time() {
        crate::places::reset();
        let now = crate::cookies::now();
        let lines: String = (0..400).map(|i| format!("V\t{}\tl\thttps://site.example/page/{i}\n", now - 400 + i)).collect();
        store::append(&crate::places::test_dir(), &lines).unwrap();
        let mut p = Shown::of("about:history", &history());
        assert_eq!(p.count(".p"), 150);
        assert_eq!(p.ask("document.getElementById('more').className"), "");
        p.click("[data-do=more]");
        assert_eq!(p.count(".p"), 300);
        // Scrolling near the end brings the rest.
        p.page.js_eval("window.scrollY=1e7;near()", &mut p.net, &mut p.fonts);
        assert_eq!(p.count(".p"), 400);
        assert_eq!(p.ask("document.getElementById('more').className"), " off");
        assert_eq!(p.count("h2"), 1, "one heading for a day, however the day came");
        // A day is forgotten whole.
        p.page.js_eval("window.scrollY=0", &mut p.net, &mut p.fonts);
        p.click("[data-do=day]");
        assert_eq!((p.count(".p"), crate::places::with(|s| s.history.visits.len())), (0, 0));
    }

    #[test]
    fn the_bookmarks_page_keeps_the_folders_in_order() {
        crate::places::reset();
        let work = crate::places::change(|t, now| {
            t.add(super::super::BAR, None, "Zebra", Some("https://z.example/"), now);
            t.add(super::super::BAR, None, "apple <pie>", Some("https://a.example/pie"), now);
            let work = t.add(super::super::BAR, None, "Work", None, now).unwrap();
            t.add(work, None, "Tracker", Some("https://work.example/tracker"), now);
            t.add(super::super::OTHER, None, "Elsewhere", Some("https://else.example/"), now);
            work
        })
        .unwrap();
        let mut p = Shown::of("about:bookmarks", &bookmarks());
        assert_eq!(p.text(".f"), "Bookmarks bar2|Work1|Other bookmarks1", "the folders, each with how many bookmarks it has");
        assert_eq!(p.text(".p a, .p .name"), "Zebra|apple <pie>|Work");
        // A folder is opened from the tree or from the list.
        p.click(".p .name");
        assert_eq!((p.text(".p a"), p.text(".f.on")), ("Tracker".to_string(), "Work1".to_string()));
        p.click(".f");
        // Looking for words finds bookmarks wherever they are.
        p.type_in("q", "example TRACK");
        assert_eq!(p.text(".p a"), "Tracker");
        p.type_in("q", "");
        // By name; then one moved down, and back up.
        p.click("[data-do=sort]");
        assert_eq!(p.text(".p a, .p .name"), "Work|apple <pie>|Zebra");
        p.click(".p:nth-of-type(2) [data-do=down]");
        assert_eq!(p.text(".p a, .p .name"), "Work|Zebra|apple <pie>");
        p.click(".p:nth-of-type(3) [data-do=up]");
        assert_eq!(p.text(".p a, .p .name"), "Work|apple <pie>|Zebra");
        // A new folder and a new bookmark, whose address is taken as the address field takes it.
        p.click("[data-do=newfolder]");
        p.type_in("ft", "Reading");
        p.click("[data-do=save]");
        p.click("[data-do=newmark]");
        p.type_in("ft", "News");
        p.type_in("fu", "news.example/today");
        p.click("[data-do=save]");
        assert_eq!(p.text(".p a, .p .name"), "Work|apple <pie>|Zebra|Reading|News");
        assert!(crate::places::marked(&Url::parse("https://news.example/today").unwrap()));
        // Edited.
        p.click(".p:nth-of-type(3) [data-do=edit]");
        assert_eq!(p.ask("document.getElementById('ft').value+' '+document.getElementById('fu').value"), "Zebra https://z.example/");
        p.type_in("ft", "Zebras");
        p.click("[data-do=save]");
        assert_eq!(p.text(".p:nth-of-type(3) a"), "Zebras");
        // Two chosen and moved into a folder; then taken out, and put back.
        p.click(".p:nth-of-type(2) .pick");
        p.click(".p:nth-of-type(5) .pick");
        p.click("[data-do=move]");
        assert!(p.text("#seln").starts_with("Choose the folder to move 2 to"));
        p.click(".f:nth-of-type(2)");
        assert_eq!(p.text(".p a, .p .name"), "Work|Zebras|Reading");
        let inside: Vec<String> = crate::places::with(|s| s.tree.find(work).unwrap().kids.iter().map(|k| k.title.clone()).collect());
        assert_eq!(inside, ["Tracker", "apple <pie>", "News"]);
        p.click(".p:nth-of-type(1) [data-do=del]");
        assert_eq!((p.text(".p a, .p .name"), p.text("#said")), ("Zebras|Reading".to_string(), "1 taken out: Undo puts back".to_string()));
        assert_eq!(crate::places::with(|s| s.tree.count()), 2);
        p.click("#undo");
        assert_eq!(p.text(".p a, .p .name"), "Work|Zebras|Reading");
        assert_eq!((crate::places::with(|s| s.tree.count()), p.ask("document.getElementById('undo').className")), (5, " off".to_string()));
    }

    #[test]
    fn the_bookmarks_page_drags_and_picks_and_takes_the_keys() {
        use super::super::{BAR, OTHER};
        crate::places::reset();
        let folder = crate::places::change(|t, now| {
            for name in ["One", "Two", "Three", "Four"] {
                t.add(BAR, None, name, Some(&format!("https://{name}.example/")), now);
            }
            t.add(BAR, None, "Folder", None, now).unwrap()
        })
        .unwrap();
        let inside = |id: u64| crate::places::with(|s| s.tree.find(id).unwrap().kids.iter().map(|k| k.title.clone()).collect::<Vec<_>>().join("|"));
        let mut p = Shown::of("about:bookmarks", &bookmarks());
        // Between two rows, where a line shows.
        p.drag(".p:nth-of-type(3)", ".p:nth-of-type(1)", 0.1);
        assert_eq!((p.ask("$('mark').className"), p.ask("$('ghost').className+$('ghost').textContent")), (String::new(), "Three".to_string()));
        p.let_go();
        assert_eq!((inside(BAR).as_str(), p.ask("$('mark').className")), ("Three|One|Two|Four|Folder", " off".to_string()));
        // Several at once, in the order they stand in, into a folder in the list.
        p.click(".p:nth-of-type(1) .pick");
        p.click(".p:nth-of-type(3) .pick");
        p.drag(".p:nth-of-type(3)", ".p:nth-of-type(5)", 0.5);
        assert_eq!((p.count(".p.into"), p.text("#ghost")), (1, "2 together".to_string()));
        p.let_go();
        assert_eq!((inside(BAR).as_str(), inside(folder).as_str()), ("One|Four|Folder", "Three|Two"));
        assert_eq!(p.text(".f.on"), "Bookmarks bar2", "the folder did not open as if it were pressed");
        // Into a folder of the tree, and a folder from the tree into another; never into itself.
        p.drag(".p:nth-of-type(1)", ".f:nth-of-type(3)", 0.5);
        p.let_go();
        assert_eq!((inside(BAR).as_str(), inside(OTHER).as_str()), ("Four|Folder", "One"));
        p.drag(".f:nth-of-type(2)", ".f:nth-of-type(2)", 0.9);
        p.let_go();
        p.drag(".f:nth-of-type(2)", ".f:nth-of-type(3)", 0.5);
        p.let_go();
        assert_eq!((inside(BAR).as_str(), inside(OTHER).as_str()), ("Four", "One|Folder"));
        // Escape lets go of it.
        p.click(".f:nth-of-type(2)");
        p.drag(".p:nth-of-type(1)", ".f:nth-of-type(1)", 0.5);
        p.key("Escape", 0);
        p.let_go();
        assert_eq!(inside(OTHER), "One|Folder");

        // The keys: down the rows, a stretch with Shift, Enter into a folder and Backspace out of it.
        p.run("document.activeElement.blur()");
        p.key("ArrowDown", 0);
        p.key("ArrowUp", 0);
        assert_eq!(p.text(".p.hand a, .p.hand .name"), "One");
        p.key("ArrowDown", SHIFT);
        assert_eq!(p.count(".pick:checked"), 2);
        p.key("Escape", 0);
        assert_eq!(p.count(".pick:checked"), 0);
        p.key("Enter", 0);
        assert_eq!(p.text(".p a"), "Three|Two");
        // Cut and pasted elsewhere; copied too; taken out all together and put back all together.
        p.key("a", CTRL);
        p.key("x", CTRL);
        assert_eq!((inside(folder).as_str(), p.count("#paste.off")), ("", 0));
        p.key("Backspace", 0);
        p.key("v", CTRL);
        assert_eq!(inside(OTHER), "One|Folder|Three|Two", "after the folder that was come out of, which is in hand");
        p.key("a", CTRL);
        p.key("Delete", 0);
        assert_eq!((inside(OTHER).as_str(), p.text("#said")), ("", "4 taken out: Undo puts back".to_string()));
        p.key("z", CTRL);
        assert_eq!(inside(OTHER), "One|Folder|Three|Two");
        // F2 changes the one in hand, and Enter keeps it.
        p.key("Home", 0);
        p.key("F2", 0);
        p.type_in("ft", "First");
        p.type_in("fg", "a <b>, two");
        p.type_in("fk", "F1");
        p.key("Enter", 0);
        assert_eq!((p.text(".p:nth-of-type(1) a"), p.text(".tag"), p.text(".key")), ("First".to_string(), "a <b>|two".to_string(), "f1".to_string()));
        // A tag looks for what has it, wherever it is; from there the folder is gone to.
        p.click(".f:nth-of-type(1)");
        p.type_in("q", "two first");
        assert_eq!(p.text(".p a"), "First");
        p.click(".p .tag:nth-of-type(4)");
        assert_eq!((p.ask("$('q').value"), p.text(".p a")), ("two".to_string(), "First|Two".to_string()));
        p.click("[data-do=where]");
        assert_eq!((p.text(".f.on"), p.text(".p.hand a")), ("Other bookmarks3".to_string(), "First".to_string()));
        // An address that is there already is said to be, and all of a folder is opened in tabs.
        p.click("[data-do=newmark]");
        p.type_in("fu", "https://two.example/");
        p.click("[data-do=save]");
        assert!(p.text("#said").contains("in \u{201c}Other bookmarks\u{201d} already"), "{}", p.text("#said"));
        opened();
        p.click("[data-do=openall]");
        assert_eq!(opened().len(), 4);
    }

    #[test]
    fn scripts_are_shown_as_scripts_and_nothing_here_runs_them() {
        use super::super::{BAR, OTHER};
        crate::places::reset();
        let code = "javascript:window.ran=1;document.title='Ran'";
        crate::places::change(|t, now| {
            t.add(BAR, None, "Gad<b>get</b>", Some(code), now);
            t.add(BAR, None, "Page", Some("https://page.example/"), now);
            t.add(OTHER, None, "", Some(code), now);
        });
        let mut p = Shown::of("about:bookmarks", &bookmarks());
        assert_eq!((p.text(".p .name"), p.text(".script"), p.text(".p a")), ("Gad<b>get</b>".to_string(), "script".to_string(), "Page".to_string()));
        // No link, button, key or "open" of the page leads to it, nor a link made from its address.
        p.click(".p .name");
        p.click(".p .js");
        p.key("Enter", 0);
        p.key("Enter", CTRL);
        p.click(".p:nth-of-type(1) .pick");
        p.click("[data-do=opensel]");
        p.click("[data-do=openall]");
        assert_eq!(p.ask("[].filter.call(document.querySelectorAll('*'),function(e){return /javascript:/i.test(e.getAttribute('href')||e.getAttribute('src')||'')}).length"), "0");
        assert_eq!(opened().iter().map(Url::as_str).collect::<Vec<_>>(), ["https://page.example/"]);
        assert_eq!((p.ask("typeof window.ran"), p.ask("document.title")), ("undefined".to_string(), "Bookmarks".to_string()));
        // The new tab shows the bar's pages and not its scripts.
        let bar = ask(&Url::parse("about:blank").unwrap(), "{\"ask\":\"newtab\"}");
        assert!(bar.contains("page.example") && !bar.contains("javascript"), "{bar}");
        // A keyword is refused for it, and words are found in its name.
        p.type_in("q", "gad");
        p.click("[data-do=edit]");
        p.type_in("fk", "g");
        p.click("[data-do=save]");
        assert!(p.text("#said").contains("no keyword"), "{}", p.text("#said"));
        // Asked to outright, a page that is not one of the web does not run it; one of the web does, if it is the one meant.
        let at = |u: &str| Url::parse(u).unwrap();
        let code = store::script(code).unwrap();
        for own in ["about:bookmarks", "about:history", "about:blank", "data:text/html,x", "chrome-extension://abcdefghijklmnopabcdefghijklmnop/page.html"] {
            let mut p = Shown::of(own, "<!DOCTYPE html><title>T</title><p>x<script>var here = 1</script>");
            assert!(p.page.run_mark(&mut p.net, &mut p.fonts, &at(own), &code).is_none(), "{own}");
            assert_eq!(p.ask("typeof window.ran"), "undefined", "{own}");
        }
        let mut p = Shown::of("https://page.example/a", "<!DOCTYPE html><meta http-equiv=Content-Security-Policy content=\"script-src 'none'\"><title>T</title><p>x");
        assert!(p.page.run_mark(&mut p.net, &mut p.fonts, &at("https://other.example/a"), &code).is_none(), "the page on show was another");
        assert!(p.page.run_mark(&mut p.net, &mut p.fonts, &at("http://page.example/a"), &code).is_none());
        assert!(p.ask("typeof window.ran") != "number");
        assert!(p.page.run_mark(&mut p.net, &mut p.fonts, &at("https://page.example/b"), &code).is_some());
        assert_eq!((p.ask("window.ran"), p.ask("document.title"), p.ask("typeof __swish")), ("1".to_string(), "Ran".to_string(), "undefined".to_string()));
        // An error in one is the page's to bear.
        assert!(p.page.run_mark(&mut p.net, &mut p.fonts, &at("https://page.example/b"), "nothing.such()").is_some());
        assert_eq!(p.ask("1+1"), "2");
    }

    #[test]
    fn what_a_script_comes_to_is_a_page_if_it_is_a_string() {
        let at = Url::parse("https://page.example/a?b").unwrap();
        let of = || Shown::of(at.as_str(), "<!DOCTYPE html><meta http-equiv=Content-Security-Policy content=\"script-src 'nonce-a'; img-src 'none'\"><base href=https://base.example/><title>Old</title><p>x<script nonce=a>window.old = 1</script>");
        let mut p = of();
        let mut run = |code: &str| p.page.run_mark(&mut p.net, &mut p.fonts, &at, code);
        for code in ["1", "void 'x'", "undefined", "null", "var a = 'x'", "new String('x')", "({})", "['x']", "nothing.such()", "(function(){ document.title = 'Still' })()"] {
            assert_eq!(run(code), Some(None), "{code}");
        }
        assert_eq!((run("''"), run("var b = 'x'; b + 1")), (Some(Some(String::new())), Some(Some("x1".into()))));
        assert_eq!((p.ask("document.title"), p.ask("typeof window.old")), ("Still".to_string(), "number".to_string()));
        // One that went elsewhere wrote nothing.
        let mut q = of();
        assert_eq!(q.page.run_mark(&mut q.net, &mut q.fonts, &at, "location.href = 'https://else.example/'"), Some(None));
        // What it wrote is a document of its own, at the same address and held to the same policy.
        let code = "'<title>New &amp; own</title><p id=was>' + document.title + '</p><script>window.bad = 1</' + 'script><script nonce=a>window.good = 1</' + 'script>'";
        let html = p.page.run_mark(&mut p.net, &mut p.fonts, &at, code).flatten().unwrap();
        p.page = p.page.written(&html, &mut p.net, &mut p.fonts);
        assert_eq!((p.ask("document.title"), p.text("#was")), ("New & own".to_string(), "Still".to_string()));
        assert_eq!(p.ask("[location.href, origin, document.baseURI].join(' ')"), "https://page.example/a?b https://page.example https://page.example/a?b");
        assert_eq!(p.ask("[typeof old, typeof bad, typeof good].join(' ')"), "undefined undefined number");
        assert!(!crate::csp::image(&Url::parse("https://page.example/i.png").unwrap()));
        // And what is written by that one again.
        let html = p.page.run_mark(&mut p.net, &mut p.fonts, &at, "'<script>window.bad = 1</' + 'script><script nonce=a>window.good = 2</' + 'script>twice'").flatten().unwrap();
        p.page = p.page.written(&html, &mut p.net, &mut p.fonts);
        assert_eq!((p.ask("typeof bad + good"), p.text("body")), ("undefined2".to_string(), "twice".to_string()));
    }

    #[test]
    fn separators_are_put_between_bookmarks_and_handled_like_them() {
        use super::super::BAR;
        crate::places::reset();
        crate::places::change(|t, now| {
            for name in ["c", "b", "a"] {
                t.add(BAR, None, name, Some(&format!("https://{name}.example/")), now);
            }
        });
        let bar = || crate::places::with(|s| s.tree.roots[0].kids.iter().map(|k| if k.rule { "-" } else { k.title.as_str() }).collect::<String>());
        let mut p = Shown::of("about:bookmarks", &bookmarks());
        // At the end; or after the row in hand.
        p.click("[data-do=divide]");
        assert_eq!(bar(), "cba-");
        p.key("ArrowDown", 0);
        p.click("[data-do=divide]");
        assert_eq!((bar().as_str(), p.count(".p"), p.count(".p .line"), p.text(".f.on").as_str()), ("c-ba-", 5, 2, "Bookmarks bar3"));
        // It is not edited nor gone to, and words do not find it.
        assert_eq!((p.count("[data-do=edit]"), p.count("[data-do=del]")), (3, 5));
        p.key("ArrowDown", 0);
        p.key("F2", 0);
        p.key("Enter", 0);
        assert_eq!(p.ask("form+' '+location.href"), "null about:bookmarks");
        p.type_in("q", "a");
        assert_eq!(p.text(".p a"), "c|b|a", "(all have the letter in their addresses)");
        p.type_in("q", "");
        // What is between two of them is put in order by itself; it is moved, cut and deleted as the others are.
        p.click("[data-do=sort]");
        assert_eq!(bar(), "c-ab-");
        p.click(".p:nth-of-type(2) [data-do=down]");
        assert_eq!(bar(), "ca-b-");
        p.click(".p:nth-of-type(5) [data-do=del]");
        assert_eq!(bar(), "ca-b");
        p.click("[data-do=undo]");
        assert_eq!(bar(), "ca-b-");
        p.drag(".p:nth-of-type(5)", ".p:nth-of-type(1)", 0.1);
        p.let_go();
        assert_eq!(bar(), "-ca-b");
    }

    #[test]
    fn the_history_of_another_browser_comes_in_once() {
        use super::super::sqlite::tests::make;
        use super::super::sqlite::Val;
        crate::places::reset();
        let dir = std::env::temp_dir().join(format!("swish-places-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("History");
        let now = crate::cookies::now();
        let visit = |url: i64, ago: i64| vec![Val::Null, Val::Int(url), Val::Int((now - ago + 11_644_473_600) * 1_000_000 + 5), Val::Int(0x3000_0001)];
        let url = |url: &str, title: &str, hidden: i64| vec![Val::Null, Val::Text(url.into()), Val::Text(title.into()), Val::Int(hidden)];
        let urls = vec![url("https://here.example/", "Their name", 0), url("https://there.example/", "There <b>", 0), url("https://hidden.example/", "", 1)];
        let history = make(&[
            ("CREATE TABLE urls(id INTEGER PRIMARY KEY, url, title, hidden)", urls),
            ("CREATE TABLE visits(id INTEGER PRIMARY KEY, url, visit_time, transition)", vec![visit(1, 50), visit(1, 50), visit(2, 40), visit(3, 30), visit(1, 20), visit(2, 100 * DAY)]),
        ]);
        std::fs::write(&file, &history).unwrap();
        visits(&[("https://here.example/", "Our name", 50), ("https://own.example/", "Own", 30)]);
        let mut p = Shown::of("about:history", &super::history());
        p.click("[data-do=port]");
        assert!(p.text("#found").contains("No browser was found"));
        p.type_in("path", &file.to_string_lossy());
        p.click("[data-do=importfile]");
        assert_eq!(p.text("#said"), "2 visits came in from a file. 1 visit from more than 90 days ago left out: that is longer than visits are kept here");
        assert_eq!(p.text(".p a"), "Our name|Own|There <b>|Our name", "in the order of their times; what was here keeps its name");
        assert_eq!(crate::places::with(|s| s.history.find("https://there.example/").map(|p| (p.visits, p.typed))), Some((1, 1)));
        // A second time nothing is new; and the file is as it was, with nothing beside it.
        p.click("[data-do=importfile]");
        assert!(p.text("#said").starts_with("Every visit in a file is here already"), "{}", p.text("#said"));
        assert_eq!((p.count(".p"), std::fs::read(&file).unwrap() == history, std::fs::read_dir(&dir).unwrap().count()), (4, true, 1));
        // They are there when the store is read again.
        let again = store::Store::open(Some(crate::places::test_dir()));
        assert_eq!((again.history.visits.len(), again.history.bad), (4, 0));
        p.type_in("path", "");
        p.click("[data-do=importfile]");
        assert_eq!(p.text("#said"), "Say which file: its whole path");
        p.type_in("path", &dir.join("none").to_string_lossy());
        p.click("[data-do=importfile]");
        assert!(p.text("#said").contains("none"));
        // A private window adds nothing.
        crate::places::forget();
        crate::places::set_private(true);
        p.type_in("path", &file.to_string_lossy());
        p.click("[data-do=importfile]");
        crate::places::set_private(false);
        assert_eq!((p.text("#said").as_str(), crate::places::with(|s| s.history.visits.len())), ("A private window adds nothing to the history", 0));
        // Nobody asks for it but the browser's own page.
        let asked = json!({ "ask": "import", "from": "file", "path": file }).to_string();
        for from in ["https://evil.example/", "about:blank"] {
            assert_eq!(ask(&Url::parse(from).unwrap(), &asked), "{}", "{from}");
        }
        assert_eq!(crate::places::with(|s| s.history.visits.len()), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_to_bring_in_is_chosen_with_the_systems_own_means() {
        crate::places::reset();
        let dir = std::env::temp_dir().join(format!("swish-places-choose-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("marks.html");
        std::fs::write(&file, "<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p><DT><A HREF=\"https://in.example/\" TAGS=\"x,y\" SHORTCUTURL=\"in\">In</A><DT><A HREF=\"javascript:go()\">Go</A></DL>").unwrap();
        let mut p = Shown::of("about:bookmarks", &bookmarks());
        // (The chooser has answered before it is asked: no test opens one.)
        crate::places::answer(Some(Some(file)));
        p.click("[data-do=port]");
        p.click("[data-do=choose]");
        assert_eq!(p.ask("waiting"), "true");
        p.run("wait()");
        assert!(p.text("#said").starts_with("2 bookmarks came in from a file, 1 of them scripts"), "{}", p.text("#said"));
        assert_eq!(crate::places::with(|s| s.tree.by_url("https://in.example/").map(|n| (n.tags.join("|"), n.keyword.clone()))), Some(("x|y".to_string(), "in".to_string())));
        // Nothing chosen, nothing said; and with no chooser the path can be typed.
        crate::places::answer(Some(None));
        p.click("[data-do=choose]");
        p.run("wait()");
        assert_eq!((p.text("#said"), p.ask("waiting")), (String::new(), "false".to_string()));
        crate::places::answer(None);
        p.click("[data-do=choose]");
        p.run("wait()");
        assert!(p.text("#said").contains("type the path"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn bookmarks_go_out_to_a_file_and_come_in_from_one() {
        crate::places::reset();
        let dir = std::env::temp_dir().join(format!("swish-places-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::downloads::keep_in(&dir);
        crate::places::change(|t, now| {
            let f = t.add(super::super::BAR, None, "Folder", None, now).unwrap();
            t.add(f, None, "Inside", Some("https://in.example/"), now);
            t.add(super::super::OTHER, None, "Outside", Some("https://out.example/"), now);
        });
        let mut p = Shown::of("about:bookmarks", &bookmarks());
        p.click("[data-do=port]");
        p.click("[data-do=export]");
        let said = p.text("#said");
        let path = said.strip_prefix("Written to ").unwrap_or_else(|| panic!("{said}")).to_string();
        let html = std::fs::read_to_string(&path).unwrap();
        assert!(html.starts_with("<!DOCTYPE NETSCAPE-Bookmark-file-1>") && html.contains("<A HREF=\"https://in.example/\"") && html.contains("<A HREF=\"https://out.example/\""));
        // The same file brought in again goes in a folder of its own.
        p.type_in("path", &path);
        p.click("[data-do=importfile]");
        assert_eq!(p.text("#said"), "2 bookmarks came in from a file");
        assert_eq!(crate::places::with(|s| (s.tree.count(), s.tree.roots[1].kids[1].title.clone())), (4, "Imported from a file".to_string()));
        p.type_in("path", "");
        p.click("[data-do=importfile]");
        assert_eq!(p.text("#said"), "Say which file: its whole path");
        p.type_in("path", &dir.join("nothing.html").to_string_lossy());
        p.click("[data-do=importfile]");
        assert!(p.text("#said").contains("nothing.html"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_pages_of_the_browser_are_answered() {
        crate::places::reset();
        visits(&[("https://seen.example/", "Seen", 10)]);
        let page = |a: &str| Url::parse(a).unwrap();
        assert_eq!(ask(&page("https://evil.example/"), "{\"ask\":\"history\"}"), "{}");
        assert_eq!(ask(&page("data:text/html,x"), "{\"ask\":\"tree\"}"), "{}");
        // And each page only what is its own: the new tab cannot read the history, nor change the bookmarks.
        assert_eq!(ask(&page("about:blank"), "{\"ask\":\"history\"}"), "{}");
        assert_eq!(ask(&page("about:history"), "{\"ask\":\"remove\",\"ids\":[1]}"), "{}");
        assert_eq!(ask(&page("about:history"), "not json"), "{}");
        assert!(ask(&page("about:history#clear"), "{\"ask\":\"history\"}").contains("seen.example"));
        let top = ask(&page("about:blank"), "{\"ask\":\"newtab\"}");
        assert!(top.contains("\"ready\":true") && top.contains("https://seen.example/"), "{top}");
        // A tile taken off the new tab stays off.
        ask(&page("about:blank"), "{\"ask\":\"hide\",\"url\":\"https://seen.example/\"}");
        assert!(!ask(&page("about:blank"), "{\"ask\":\"newtab\"}").contains("seen.example"));
        // What a web page's script calls gets nothing either.
        let mut p = Shown::of("https://evil.example/", "<!DOCTYPE html><p>x<script>var here = 1</script>");
        assert_eq!(p.ask("typeof __swish=='function'?__swish('{\"ask\":\"tree\"}'):'{}'"), "{}");
        // Nor by taking the address of one of the browser's own: only a page of no site could try.
        let mut p = Shown::of("data:text/html,x", "<!DOCTYPE html><p>x<script>try{history.pushState(0,'','about:bookmarks')}catch(e){}</script>");
        assert_eq!(p.ask("typeof __swish"), "undefined");
    }

    #[test]
    fn a_new_tab_shows_the_places_gone_to_most() {
        crate::places::reset();
        visits(&[("https://often.example/", "Often", 50), ("https://often.example/", "Often", 40), ("https://once.example/x", "", 30)]);
        crate::places::change(|t, now| t.add(super::super::BAR, None, "Marked", Some("https://marked.example/"), now));
        let mut p = Shown::of("about:blank", &format!("<!DOCTYPE html><title>New Tab</title>{NEW_TAB}"));
        assert_eq!(p.text(".tile span"), "Often|once.example");
        assert_eq!(p.text("#marks a"), "Marked");
        p.click(".tile i");
        assert_eq!(p.text(".tile span"), "once.example");
        assert_eq!(day_name(1798761599, 1798761600), "Yesterday - Thursday, 31 December 2026");
        assert_eq!((day_name(0, 0), day_name(0, 10 * DAY)), ("Today - Thursday, 1 January 1970".to_string(), "Thursday, 1 January 1970".to_string()));
        assert_eq!(day_ends(1798761599), (1798675200, 1798761599));
    }
}
