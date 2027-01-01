//! The browser's own pages about places: `about:bookmarks`, `about:history`, and the part of a
//! new tab that shows the places gone to most.
//!
//! Each is a page like any other, with a script that asks the browser for what it shows and
//! tells it what to change. It does so through one function, `__swish`, which takes and gives
//! JSON, and which answers only these pages (and none of them when shown in a frame).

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
            let host = store::host_of(u);
            v["c"] = json!(badge(host));
            if let Some(i) = crate::favicon::data_url(u) {
                v["i"] = json!(i);
            }
        }
        None => v["kids"] = Value::Array(n.kids.iter().map(node_json).collect()),
    }
    v
}

fn tree_json(t: &Tree, undo: usize, said: &str) -> Value {
    let found: Vec<&str> = super::port::installed().iter().map(|f| f.name).collect();
    json!({ "roots": [node_json(&t.roots[0]), node_json(&t.roots[1])], "undo": undo, "said": said, "found": found })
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

/// Answer what one of the browser's own pages asks. `page` is the page that asks: others get nothing.
pub fn ask(page: &Url, text: &str) -> String {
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
            super::with(|s| tree_json(&s.tree, s.undo.len(), ""))
        }
        ('b', "add" | "edit" | "move" | "sort") => {
            let (title, url) = (text_of("title"), text_of("url"));
            // What is typed for an address is taken as the address field takes it.
            let url = (!url.trim().is_empty()).then(|| if Url::parse(url.trim()).is_ok_and(|u| u.scheme().len() > 1) { url.trim().to_string() } else { format!("https://{}", url.trim()) });
            let bad = url.as_deref().is_some_and(|u| !store::may_mark(u));
            let id = v["id"].as_u64().unwrap_or(0);
            let parent = v["parent"].as_u64().unwrap_or(super::OTHER);
            let which = ids(&v["ids"]);
            let done = if bad {
                None
            } else {
                super::change(|t, now| match what {
                    "add" => t.add(parent, None, &title, url.as_deref(), now).is_some(),
                    "edit" => t.edit(id, Some(&title), url.as_deref()),
                    "sort" => t.sort(id),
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
                _ if bad => "That is not an address that can be a bookmark",
                Some(true) => "",
                Some(false) => "That could not be done",
                None => "The bookmarks could not be changed",
            };
            super::with(|s| tree_json(&s.tree, s.undo.len(), said))
        }
        ('b', "remove") => {
            let which = ids(&v["ids"]);
            let n = super::with(|s| s.remove(&which));
            super::touch();
            super::with(|s| tree_json(&s.tree, s.undo.len(), &if n == 0 { String::new() } else { format!("{n} taken out: Undo puts back") }))
        }
        ('b', "undo") => {
            super::with(|s| s.put_back());
            super::touch();
            super::with(|s| tree_json(&s.tree, s.undo.len(), ""))
        }
        ('b', "import") => {
            let from = text_of("from");
            let found = if from == "file" {
                let path = text_of("path");
                let path = path.trim().trim_matches('"');
                (!path.is_empty()).then(|| ("a file".to_string(), std::path::PathBuf::from(path)))
            } else {
                super::port::installed().into_iter().find(|f| f.name == from).map(|f| (f.name.to_string(), f.path))
            };
            let said = match found {
                Some((name, path)) => bring_in(&path, &name),
                None => "Say which file: its whole path".to_string(),
            };
            super::with(|s| tree_json(&s.tree, s.undo.len(), &said))
        }
        ('b', "export") => {
            let said = match export() {
                Ok(path) => format!("Written to {}", path.display()),
                Err(e) => e,
            };
            super::with(|s| tree_json(&s.tree, s.undo.len(), &said))
        }
        ('n', "newtab") => match super::peek(|s| {
            let top: Vec<Value> = s.top(8, now).iter().map(|(u, t)| place_json(u, t)).collect();
            let bar: Vec<Value> = s.tree.roots[0].kids.iter().filter(|k| !k.is_folder()).take(12).map(|k| place_json(k.url.as_deref().unwrap_or(""), k.label())).collect();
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
            for (url, icon) in std::mem::take(&mut read.icons) {
                crate::favicon::adopt(&url, &icon);
            }
            match super::change(|t, now| super::port::bring_in(t, read, from, now)) {
                Some(0) => format!("There are no bookmarks in {}", path.display()),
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
.acts{flex:none;display:flex}#said{color:#7c7d84;min-height:18px;margin:0 0 10px}\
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
    const BODY: &str = "<div class=top><h1>History</h1><input id=q type=search placeholder='Search history' autofocus><button data-do=clear>Clear browsing data&hellip;</button></div>\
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
h+='<div class=p data-u=\"'+esc(v.u)+'\" data-at='+v.at+'><input type=checkbox class=pick><time>'+v.time+'</time>'+icon(v)+'<a href=\"'+esc(v.u)+'\">'+esc(v.t||v.u)+'</a><small>'+esc(v.host)+'</small><button class=x data-do=del title=\"Remove from history\">&times;</button></div>'}\
list.insertAdjacentHTML('beforeend',h);shown+=r.rows.length;more=r.more;show($('more'),more);\
var none=$('none');show(none,shown==0);\
none.textContent=q.value?'Nothing in the history matches.':r.private?'A private window adds nothing here.':'Nowhere yet. Pages you go to are listed here, for ninety days.'}\
function near(){if(more&&!busy&&window.innerHeight+window.scrollY>document.documentElement.scrollHeight-700){busy=true;load(false);busy=false}}\
q.addEventListener('input',function(){load(true)});\
window.addEventListener('scroll',near);\
list.addEventListener('change',sel);\
document.addEventListener('click',function(e){var t=doing(e);if(!t){if(e.target.className=='pick')reach(e.target,e.shiftKey);setTimeout(sel,0);return}var what=t.getAttribute('data-do'),row=rowOf(t);\
if(what=='more')load(false);\
else if(what=='del'&&row){B({ask:'forget',which:[[row.getAttribute('data-u'),+row.getAttribute('data-at')]]});load(true)}\
else if(what=='delsel'){var p=picks(),w=[];for(var i=0;i<p.length;i++)w.push([p[i].getAttribute('data-u'),+p[i].getAttribute('data-at')]);B({ask:'forget',which:w});load(true)}\
else if(what=='nosel'){var p=picks();for(var i=0;i<p.length;i++)p[i].firstChild.checked=false;sel()}\
else if(what=='day'){B({ask:'forget_between',from:+t.getAttribute('data-from'),to:+t.getAttribute('data-to')});load(true)}\
else if(what=='clear'){var c=$('clear');show(c,/off/.test(c.className))}\
else if(what=='range'){range=t.getAttribute('data-range');var b=$('ranges').childNodes;for(var i=0;i<b.length;i++)b[i].className=b[i]==t?'on':''}\
else if(what=='doclear'){var k=[],all=['history','cookies','cache','storage','downloads'];for(var i=0;i<all.length;i++)if($('k_'+all[i]).checked)k.push(all[i]);\
var r=B({ask:'clear',range:range,kinds:k});$('said').textContent=r.said||'';show($('clear'),false);load(true)}});\
load(true);if(location.hash=='#clear')show($('clear'),true);";
    format!("<!DOCTYPE html><title>History</title>{LOOK}{BODY}<script>{COMMON}{SCRIPT}</script>")
}

/// The `about:bookmarks` page: the folders at one side, what the chosen one holds at the other.
pub fn bookmarks() -> String {
    const BODY: &str = "<div class=top><h1>Bookmarks</h1><input id=q type=search placeholder='Search bookmarks' autofocus></div>\
<div class=tools><button data-do=newmark>Add bookmark</button><button data-do=newfolder>New folder</button><button data-do=sort>Sort by name</button>\
<button data-do=undo id=undo class=off>Undo delete</button><button data-do=port>Import and export&hellip;</button></div>\
<div id=port class='panel off'><b>Import and export</b><div id=found></div>\
<div class=row><input type=text id=path placeholder='The path of a file of bookmarks: an exported .html, a Bookmarks file, a .jsonlz4 backup'><button data-do=importfile>Import the file</button></div>\
<div class=row><button data-do=export>Export to an HTML file in Downloads</button><button data-do=port>Close</button></div></div>\
<div id=form class='panel off'><b id=formt></b><div class=row><input type=text id=ft placeholder=Name></div><div class=row id=fur><input type=text id=fu placeholder=Address></div>\
<div class=row><button class=go data-do=save>Save</button><button data-do=nosave>Cancel</button></div></div>\
<p id=said></p>\
<div id=sel class='sel off'><span id=seln></span><button data-do=move id=moveb>Move to&hellip;</button><button data-do=delsel>Delete</button><button data-do=nosel>Cancel</button></div>\
<div class=cols><div id=tree></div><div id=list></div></div>";
    const SCRIPT: &str = "var q=$('q'),T=null,cur=1,moving=false,form=null;\
function find(n,id){if(n.id==id)return n;if(n.kids)for(var i=0;i<n.kids.length;i++){var f=find(n.kids[i],id);if(f)return f}return null}\
function node(id){return find(T.roots[0],id)||find(T.roots[1],id)}\
function take(r){T=r;if(!node(cur)||!node(cur).kids)cur=1;$('said').textContent=r.said||'';render()}\
function picks(){var a=[],c=$('list').querySelectorAll('.pick');for(var i=0;i<c.length;i++)if(c[i].checked)a.push(+c[i].parentNode.getAttribute('data-id'));return a}\
function sel(){var n=picks().length;show($('sel'),n>0);$('seln').textContent=moving?'Choose the folder to move '+n+' to, at the left':n+' selected';$('moveb').className=moving?'on':''}\
function count(n){var c=0;for(var i=0;i<n.kids.length;i++)c+=n.kids[i].kids?0:1;return c}\
function folders(n,d){var h='<div class=\"f'+(n.id==cur&&!q.value?' on':'')+'\" data-do=open data-id='+n.id+' style=\"padding-left:'+(8+d*16)+'px\"><span class=fo></span>'+esc(n.t)+'<i>'+count(n)+'</i></div>';\
for(var i=0;i<n.kids.length;i++)if(n.kids[i].kids)h+=folders(n.kids[i],d+1);return h}\
function row(n,flat){var acts='<span class=acts>'+(flat?'':'<button data-do=up title=\"Move up\">&uarr;</button><button data-do=down title=\"Move down\">&darr;</button>')+'<button data-do=edit>Edit</button><button data-do=del>Delete</button></span>';\
if(n.kids)return '<div class=p data-id='+n.id+'><input type=checkbox class=pick><span class=fo></span><span class=name data-do=open data-id='+n.id+'>'+esc(n.t)+'</span><small>'+n.kids.length+' inside</small><time class=date>'+n.d+'</time>'+acts+'</div>';\
return '<div class=p data-id='+n.id+'><input type=checkbox class=pick>'+icon(n)+'<a href=\"'+esc(n.u)+'\">'+esc(n.t||n.u)+'</a><small>'+esc(n.u)+'</small><time class=date>'+n.d+'</time>'+acts+'</div>'}\
function search(n,words,out){if(n.kids){for(var i=0;i<n.kids.length;i++)search(n.kids[i],words,out);return}var hay=(n.t+' '+n.u).toLowerCase();\
for(var i=0;i<words.length;i++)if(hay.indexOf(words[i])<0)return;if(out.length<300)out.push(n)}\
function render(){$('tree').innerHTML=folders(T.roots[0],0)+folders(T.roots[1],0);var h='',words=q.value.toLowerCase().split(/\\s+/).filter(function(w){return w});\
if(words.length){var out=[];search(T.roots[0],words,out);search(T.roots[1],words,out);for(var i=0;i<out.length;i++)h+=row(out[i],true);if(!out.length)h='<p class=none>No bookmark matches.</p>'}\
else{var k=node(cur).kids;for(var i=0;i<k.length;i++)h+=row(k[i],false);if(!k.length)h='<p class=none>This folder is empty. Ctrl+D bookmarks the page you are on.</p>'}\
$('list').innerHTML=h;show($('undo'),T.undo>0);\
var f='';for(var i=0;i<T.found.length;i++)f+='<button data-do=import data-from=\"'+esc(T.found[i])+'\">Import from '+esc(T.found[i])+'</button> ';$('found').innerHTML=f;sel()}\
function ask(o){moving=false;take(B(o))}\
function edit(what,n){form=what;show($('form'),true);show($('fur'),what=='newmark'||(n&&!n.kids));$('formt').textContent=what=='newmark'?'Add a bookmark':what=='newfolder'?'New folder':'Edit';\
$('ft').value=n?n.t:'';$('fu').value=n&&n.u?n.u:'';$('ft').focus()}\
q.addEventListener('input',render);$('list').addEventListener('change',sel);\
document.addEventListener('click',function(e){var t=doing(e);if(!t){setTimeout(sel,0);return}var what=t.getAttribute('data-do'),r=rowOf(t),id=r?+r.getAttribute('data-id'):0;\
if(what=='open'){var to=+t.getAttribute('data-id');if(moving){ask({ask:'move',ids:picks(),parent:to})}else{cur=to;q.value='';render()}}\
else if(what=='newmark'||what=='newfolder')edit(what,null);\
else if(what=='edit')edit(id,node(id));\
else if(what=='nosave'){form=null;show($('form'),false)}\
else if(what=='save'){var o=form=='newmark'?{ask:'add',parent:cur,title:$('ft').value,url:$('fu').value}:form=='newfolder'?{ask:'add',parent:cur,title:$('ft').value}:{ask:'edit',id:form,title:$('ft').value,url:$('fu').value};\
if(form=='newmark'&&!$('fu').value){$('said').textContent='Say what address the bookmark is for';return}form=null;show($('form'),false);ask(o)}\
else if(what=='del')ask({ask:'remove',ids:[id]});\
else if(what=='delsel')ask({ask:'remove',ids:picks()});\
else if(what=='nosel'){moving=false;var c=$('list').querySelectorAll('.pick');for(var i=0;i<c.length;i++)c[i].checked=false;sel()}\
else if(what=='move'){moving=!moving;sel()}\
else if(what=='up'||what=='down'){var k=node(cur).kids,at=0;for(var i=0;i<k.length;i++)if(k[i].id==id)at=i;ask({ask:'move',ids:[id],parent:cur,at:what=='up'?Math.max(0,at-1):at+2})}\
else if(what=='sort')ask({ask:'sort',id:cur});\
else if(what=='undo')ask({ask:'undo'});\
else if(what=='port'){var p=$('port');show(p,/off/.test(p.className))}\
else if(what=='import')ask({ask:'import',from:t.getAttribute('data-from')});\
else if(what=='importfile')ask({ask:'import',from:'file',path:$('path').value});\
else if(what=='export')ask({ask:'export'})});\
take(B({ask:'tree'}));if(location.hash=='#port')show($('port'),true);";
    format!("<!DOCTYPE html><title>Bookmarks</title>{LOOK}{BODY}<script>{COMMON}{SCRIPT}</script>")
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
    }

    impl Shown {
        fn of(address: &str, html: &str) -> Shown {
            let (mut net, mut fonts) = (Net::default(), Fonts::new());
            let page = Page::build(&Url::parse(address).unwrap(), html, &mut net, &mut fonts, 1000.0, 700.0, true);
            Shown { page, net, fonts }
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
