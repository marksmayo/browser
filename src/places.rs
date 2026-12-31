//! Where the user has been and what they marked to come back to: history and bookmarks, kept in
//! the profile folder. Each change reads the file first, so that windows do not undo one another.
use serde_json::{json, Value};
use url::Url;

/// No more visits are remembered than this.
const MOST: usize = 2000;

#[derive(Default)]
struct Places {
    /// Address, title and when (seconds since 1970), oldest first.
    history: Vec<(String, String, i64)>,
    /// Address and title, in the order they were marked.
    bookmarks: Vec<(String, String)>,
}

#[cfg(test)]
thread_local! {
    /// Tests keep their places to themselves, and off the disk.
    static KEPT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

#[cfg(not(test))]
fn file() -> Option<std::path::PathBuf> {
    Some(crate::ext::profile_dir()?.join("places.json"))
}

fn read() -> Places {
    #[cfg(test)]
    let text = Some(KEPT.with(|k| k.borrow().clone()));
    #[cfg(not(test))]
    let text = file().and_then(|f| std::fs::read_to_string(f).ok());
    let v: Value = text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    Places {
        history: list("history").iter().map(|e| (text(e, "url"), text(e, "title"), e["at"].as_i64().unwrap_or(0))).collect(),
        bookmarks: list("bookmarks").iter().map(|e| (text(e, "url"), text(e, "title"))).collect(),
    }
}

fn write(p: &Places) {
    let v = json!({
        "history": p.history.iter().map(|(url, title, at)| json!({ "url": url, "title": title, "at": at })).collect::<Vec<_>>(),
        "bookmarks": p.bookmarks.iter().map(|(url, title)| json!({ "url": url, "title": title })).collect::<Vec<_>>(),
    });
    #[cfg(test)]
    KEPT.with(|k| *k.borrow_mut() = v.to_string());
    #[cfg(not(test))]
    if let Some(f) = file() {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let part = f.with_extension("json.part");
        if std::fs::write(&part, v.to_string()).is_ok() {
            let _ = std::fs::rename(&part, f);
        }
    }
}

/// A page was gone to. A private session leaves no trace of it, and the browser's own pages are not places.
pub fn visit(url: &Url) {
    if crate::ext::private() || !matches!(url.scheme(), "http" | "https" | "file") {
        return;
    }
    let mut p = read();
    // Going to the same page again and again is one visit.
    if p.history.last().is_none_or(|last| last.0 != url.as_str()) {
        p.history.push((url.to_string(), String::new(), crate::cookies::now()));
        let over = p.history.len().saturating_sub(MOST);
        p.history.drain(..over);
        write(&p);
    }
}

/// The page last gone to turned out to be called this.
pub fn name(url: &Url, title: &str) {
    if crate::ext::private() || title.is_empty() {
        return;
    }
    let mut p = read();
    if let Some(last) = p.history.last_mut().filter(|last| last.0 == url.as_str() && last.1 != title) {
        last.1 = title.to_string();
        write(&p);
    }
}

pub fn forget() {
    let mut p = read();
    p.history.clear();
    write(&p);
}

pub fn marked(url: &Url) -> bool {
    read().bookmarks.iter().any(|b| b.0 == url.as_str())
}

/// Mark a page to come back to, or take the mark off. Answers whether it is marked now.
pub fn mark(url: &Url, title: &str) -> bool {
    let mut p = read();
    let before = p.bookmarks.len();
    p.bookmarks.retain(|b| b.0 != url.as_str());
    let now = p.bookmarks.len() == before;
    if now {
        p.bookmarks.push((url.to_string(), title.to_string()));
    }
    write(&p);
    now
}

/// What to finish a typed address with: the place gone to most that begins so.
pub fn complete(typed: &str) -> Option<String> {
    if typed.len() < 2 || typed.contains(' ') {
        return None;
    }
    let p = read();
    let bare = |u: &str| u.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").to_string();
    let wanted = bare(typed);
    let mut counts: Vec<(String, usize)> = Vec::new();
    for u in p.bookmarks.iter().map(|b| &b.0).chain(p.history.iter().map(|h| &h.0)) {
        let Some(host) = Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())) else { continue };
        if host.starts_with(&wanted) {
            match counts.iter_mut().find(|c| c.0 == host) {
                Some(c) => c.1 += 1,
                None => counts.push((host, 1)),
            }
        }
    }
    counts.into_iter().max_by_key(|c| c.1).map(|c| c.0)
}

/// The day a time falls on, as "2026-12-31", and the time of day, as "09:05" (UTC).
fn day(at: i64) -> (String, String) {
    let (days, secs) = (at.div_euclid(86400), at.rem_euclid(86400));
    // Days to a date in the calendar, by the usual reckoning from the first of March.
    let z = days + 719468;
    let (era, doe) = (z.div_euclid(146097), z.rem_euclid(146097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    (format!("{y}-{m:02}-{d:02}"), format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60))
}

const LOOK: &str = "<style>body{font-family:sans-serif;margin:0 auto;max-width:760px;padding:34px 24px;background:#f8f7f3;color:#1b1d26}\
h1{font-size:30px;margin:0 0 22px}h2{font-size:14px;color:#7c7d84;margin:26px 0 8px;font-weight:normal}\
.p{display:block;padding:8px 12px;border-radius:8px;text-decoration:none;color:#1b1d26;font-size:15px}.p:hover{background:#ebe9e3}\
.p small{color:#7c7d84;margin-left:10px;font-size:12px}.p time{color:#7c7d84;font-size:12px;margin-right:12px}.none{color:#7c7d84}</style>";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

fn row(url: &str, title: &str, when: &str) -> String {
    let short: String = url.chars().take(90).collect();
    let time = if when.is_empty() { String::new() } else { format!("<time>{when}</time>") };
    format!("<a class=p href=\"{}\">{time}{}<small>{}</small></a>", esc(url), esc(if title.is_empty() { &short } else { title }), esc(&short))
}

/// The `about:bookmarks` page.
pub fn bookmarks_page() -> String {
    let p = read();
    let rows: String = p.bookmarks.iter().map(|(url, title)| row(url, title, "")).collect();
    let none = "<p class=none>Nothing is marked yet. Ctrl+D marks the page you are on, or takes the mark off.</p>";
    format!("<!DOCTYPE html><title>Bookmarks</title>{LOOK}<h1>Bookmarks</h1>{}", if rows.is_empty() { none.to_string() } else { rows })
}

/// The `about:history` page: the latest first, a heading for each day.
pub fn history_page() -> String {
    let p = read();
    let mut out = String::new();
    let mut last = String::new();
    for (url, title, at) in p.history.iter().rev() {
        let (date, time) = day(*at);
        if date != last {
            out.push_str(&format!("<h2>{date}</h2>"));
            last = date;
        }
        out.push_str(&row(url, title, &time));
    }
    let note = if crate::ext::private() { "A private window adds nothing here." } else { "Nowhere yet. Ctrl+Shift+Delete forgets everything here." };
    format!("<!DOCTYPE html><title>History</title>{LOOK}<h1>History</h1>{}", if out.is_empty() { format!("<p class=none>{note}</p>") } else { out })
}
