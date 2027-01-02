//! Cookies, and the other things sites ask to be remembered by: which of them insist on HTTPS.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::{Host, Url};

/// Whether cookies and cached files are kept on disk: in a window they are, for a screenshot not.
pub static PERSIST: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq)]
struct Cookie {
    name: String,
    value: String,
    domain: String,
    /// Only for `domain` itself, not for hosts under it.
    host_only: bool,
    path: String,
    /// Seconds since 1970; `None` lasts as long as the browser runs.
    expires: Option<i64>,
    secure: bool,
    http_only: bool,
    /// 0 none, 1 lax, 2 strict.
    same_site: u8,
    created: i64,
    /// The site among whose pages it was set by another, and is sent to that one again; empty for one
    /// that a site set as itself.
    part: String,
}

#[derive(Default)]
struct Jar {
    read: bool,
    cookies: Vec<Cookie>,
    /// Host, until when, and whether hosts under it are meant too.
    https: Vec<(String, i64, bool)>,
    /// A write to disk is on its way.
    saving: bool,
    /// What was changed here since the file was written.
    changed: HashSet<Key>,
    changed_https: HashSet<String>,
    /// When the file was last looked at, and when what was read from it had been written.
    looked: Option<Instant>,
    seen: Option<SystemTime>,
}

static JAR: LazyLock<Mutex<Jar>> = LazyLock::new(Default::default);

/// For a test whose pages have cookies. The servers of all tests are on this machine, which is one
/// host to cookies whatever the port: until this is dropped it is this test's, and has none yet.
#[cfg(test)]
pub(crate) fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    JAR.lock().unwrap().cookies.retain(|c| !matches!(c.domain.as_str(), "127.0.0.1" | "localhost"));
    one
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// A date as HTTP headers and cookies write it, in seconds since 1970. Takes any order of parts.
pub fn parse_date(s: &str) -> Option<i64> {
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    for t in s.split(|c: char| !(c.is_ascii_alphanumeric() || c == ':')).filter(|t| !t.is_empty()) {
        if time.is_none() && t.contains(':') {
            let p: Vec<i64> = t.split(':').filter_map(|n| n.parse().ok()).collect();
            if let [h, m, s] = p[..] {
                if h > 23 || m > 59 || s > 60 {
                    return None;
                }
                time = Some(h * 3600 + m * 60 + s);
            }
        } else if let Ok(n) = t.parse::<i64>() {
            if day.is_none() && t.len() <= 2 {
                day = Some(n);
            } else if year.is_none() {
                year = Some(match n {
                    0..=69 => n + 2000,
                    70..=99 => n + 1900,
                    _ => n,
                });
            }
        } else if month.is_none() && t.len() >= 3 {
            month = t.get(..3).and_then(|m| ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|k| m.eq_ignore_ascii_case(k)));
        }
    }
    let (d, m, y) = (day?, month? as i64 + 1, year?);
    if !(1..=31).contains(&d) || !(1601..=9999).contains(&y) {
        return None;
    }
    // Days since 1970 by the civil calendar, with years counted from March.
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146097 + doe - 719468) * 86400 + time?)
}

/// Is this a name under which anyone can register, such as "co.uk"? A list of the common ones
/// rather than the full public suffix list.
fn is_suffix(domain: &str) -> bool {
    const SHARED: &[&str] = &[
        "github.io", "gitlab.io", "vercel.app", "netlify.app", "herokuapp.com", "pages.dev", "workers.dev", "web.app", "firebaseapp.com", "appspot.com",
        "blogspot.com", "cloudfront.net", "azurewebsites.net", "onrender.com", "fly.dev", "surge.sh", "glitch.me", "repl.co", "ngrok.io", "ngrok-free.app",
        "myshopify.com", "wordpress.com", "tumblr.com", "translate.goog", "s3.amazonaws.com", "neocities.org", "readthedocs.io", "deno.dev", "r2.dev",
    ];
    let mut parts = domain.rsplit('.');
    let (last, second, third) = (parts.next().unwrap_or(""), parts.next(), parts.next());
    let Some(second) = second else { return true };
    if SHARED.contains(&domain) {
        return true;
    }
    third.is_none()
        && last.len() == 2
        && matches!(second, "co" | "com" | "net" | "org" | "gov" | "edu" | "ac" | "ne" | "or" | "go" | "gob" | "gouv" | "nom" | "id" | "asn" | "mil" | "sch" | "ltd" | "plc" | "me" | "nhs" | "police" | "info" | "biz" | "geek" | "gen" | "iwi" | "kiwi" | "maori" | "school" | "govt" | "in" | "web" | "ind" | "firm" | "res" | "nic" | "lg" | "ed" | "ad" | "gr" | "re" | "pe" | "art" | "blog" | "eco" | "k12" | "idf" | "muni" | "bel" | "pol" | "av" | "bbs" | "tel" | "gv")
}

/// The part of a host that belongs to one owner: "example.co.uk" for "www.example.co.uk".
fn owner(host: &str) -> &str {
    let mut at = host.len();
    while let Some(dot) = host[..at].rfind('.') {
        if !is_suffix(&host[dot + 1..]) {
            return &host[dot + 1..];
        }
        at = dot;
    }
    host
}

/// Do two addresses belong to the same site?
pub fn same_site(a: &Url, b: &Url) -> bool {
    let site = |u: &Url| match u.host() {
        Some(Host::Domain(d)) => Some(owner(d).to_string()),
        Some(h) => Some(h.to_string()),
        None => None,
    };
    a.scheme() == b.scheme() && site(a).is_some() && site(a) == site(b)
}

/// The site an address belongs to, as a key to keep things apart by.
pub fn site(u: &Url) -> String {
    match u.host() {
        Some(Host::Domain(d)) => owner(d).to_string(),
        Some(h) => h.to_string(),
        None => u.scheme().to_string(),
    }
}

fn under(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|h| h.ends_with('.'))
}

fn path_matches(path: &str, of: &str) -> bool {
    path == of || (path.starts_with(of) && (of.ends_with('/') || path[of.len()..].starts_with('/')))
}

/// "This machine" counts as secure whatever the scheme.
fn secure(url: &Url) -> bool {
    url.scheme() == "https" || matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// Which cookie: one with the same of all these takes the place of another.
type Key = (String, String, String, bool, String);

impl Cookie {
    fn key(&self) -> Key {
        (self.name.clone(), self.domain.clone(), self.path.clone(), self.host_only, self.part.clone())
    }
}

/// What a file of cookies holds, if it is one.
fn read(file: &Path) -> Option<(Vec<Cookie>, Vec<(String, i64, bool)>)> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    let cookies = v["cookies"].as_array()?.iter().map(|c| Cookie {
        name: text(&c[0]),
        value: text(&c[1]),
        domain: text(&c[2]),
        host_only: c[3].as_bool().unwrap_or(true),
        path: text(&c[4]),
        expires: c[5].as_i64(),
        secure: c[6].as_bool().unwrap_or(true),
        http_only: c[7].as_bool().unwrap_or(true),
        same_site: c[8].as_u64().unwrap_or(1) as u8,
        created: c[9].as_i64().unwrap_or(0),
        part: text(&c[10]),
    });
    let https = v["https"].as_array().into_iter().flatten().map(|h| (text(&h[0]), h[1].as_i64().unwrap_or(0), h[2].as_bool().unwrap_or(false)));
    Some((cookies.collect(), https.collect()))
}

impl Jar {
    fn open(&mut self) {
        // Other windows write the same file: it is looked at again now and then.
        if self.read && self.looked.is_none_or(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.read = true;
        if !PERSIST.load(Ordering::Relaxed) {
            return;
        }
        self.looked = Some(Instant::now());
        if let Some(dir) = crate::ext::profile_dir() {
            self.look(&dir);
        }
    }

    /// Take over what the file says, if it was written since, but for what was changed here and is not in it yet.
    fn look(&mut self, dir: &Path) {
        let file = dir.join("cookies.json");
        let when = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        if when.is_none() || when == self.seen {
            return;
        }
        let Some((cookies, https)) = read(&file) else { return };
        self.seen = when;
        let there: HashSet<Key> = cookies.iter().map(Cookie::key).collect();
        // Cookies that go with the browser are in no file, so that they are not there says nothing.
        self.cookies.retain(|c| self.changed.contains(&c.key()) || (c.expires.is_none() && !there.contains(&c.key())));
        self.cookies.extend(cookies.into_iter().filter(|c| !self.changed.contains(&c.key())));
        self.cookies.sort_by_key(|c| c.created);
        self.https.retain(|h| self.changed_https.contains(&h.0));
        self.https.extend(https.into_iter().filter(|h| !self.changed_https.contains(&h.0)));
    }

    /// Write the file: what is in it by now, with what was changed here.
    fn write(&mut self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        // One window at a time, or what another writes between the reading and the writing would be lost.
        let lock = std::fs::File::create(dir.join("cookies.lock"))?;
        lock.lock()?;
        self.look(dir);
        let (part, file) = (dir.join("cookies.json.part"), dir.join("cookies.json"));
        std::fs::write(&part, self.json())?;
        std::fs::rename(&part, &file)?;
        self.seen = std::fs::metadata(&file)?.modified().ok();
        self.changed.clear();
        self.changed_https.clear();
        Ok(())
    }

    fn json(&self) -> String {
        let now = now();
        let cookies: Vec<serde_json::Value> = self
            .cookies
            .iter()
            .filter(|c| c.expires.is_some_and(|e| e > now))
            .map(|c| serde_json::json!([c.name, c.value, c.domain, c.host_only, c.path, c.expires, c.secure, c.http_only, c.same_site, c.created, c.part]))
            .collect();
        let https: Vec<serde_json::Value> = self.https.iter().filter(|h| h.1 > now).map(|h| serde_json::json!([h.0, h.1, h.2])).collect();
        serde_json::json!({ "cookies": cookies, "https": https }).to_string()
    }

    /// Write to disk soon: sites tend to set several cookies in a row.
    fn save(&mut self) {
        if self.saving || !PERSIST.load(Ordering::Relaxed) {
            return;
        }
        self.saving = true;
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(400));
            flush();
        });
    }

    fn put(&mut self, c: Cookie) {
        self.changed.insert(c.key());
        let old = self.cookies.iter().position(|o| o.name == c.name && o.domain == c.domain && o.path == c.path && o.host_only == c.host_only && o.part == c.part);
        let created = old.map_or(c.created, |i| self.cookies.remove(i).created);
        if c.expires.is_none_or(|e| e > now()) {
            self.cookies.push(Cookie { created, ..c });
            // Each site may keep only so many; the oldest go first.
            let last = self.cookies.len() - 1;
            let (domain, part) = (self.cookies[last].domain.clone(), self.cookies[last].part.clone());
            let mine = |c: &Cookie| c.domain == domain && c.part == part;
            if self.cookies.iter().filter(|c| mine(c)).count() > 180 {
                if let Some(i) = self.cookies.iter().position(mine) {
                    let gone = self.cookies.remove(i);
                    self.changed.insert(gone.key());
                }
            }
            if self.cookies.len() > 3000 {
                let gone = self.cookies.remove(0);
                self.changed.insert(gone.key());
            }
        }
        self.save();
    }
}

/// Forget the cookies set since a time (all of them, from 0). Answers how many went.
pub fn forget_since(from: i64) -> usize {
    let mut jar = JAR.lock().unwrap();
    jar.open();
    let before = jar.cookies.len();
    jar.cookies.retain(|c| c.created < from);
    jar.save();
    before - jar.cookies.len()
}

/// Write what is to be kept to disk now.
pub fn flush() {
    if !PERSIST.load(Ordering::Relaxed) {
        return;
    }
    let mut jar = JAR.lock().unwrap();
    if !jar.saving {
        return;
    }
    jar.saving = false;
    // What cannot be written now is still marked as changed, and goes with the next.
    if let Some(dir) = crate::ext::profile_dir() {
        let _ = jar.write(&dir);
    }
}

/// Read a cookie as `Set-Cookie` or `document.cookie` writes it.
fn parse(url: &Url, text: &str) -> Option<Cookie> {
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    let mut parts = text.split(';');
    let pair = parts.next()?;
    let (name, value) = pair.split_once('=').unwrap_or(("", pair));
    let (name, value) = (name.trim(), value.trim());
    if (name.is_empty() && value.is_empty()) || name.len() + value.len() > 4096 || text.bytes().any(|b| b < 0x20 && b != b'\t') {
        return None;
    }
    let path = url.path();
    let default_path = match path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => path[..i].to_string(),
    };
    let mut c = Cookie { name: name.into(), value: value.into(), domain: host.clone(), host_only: true, path: default_path, expires: None, secure: false, http_only: false, same_site: 1, created: now(), part: String::new() };
    let mut age = None;
    for p in parts {
        let (k, v) = p.split_once('=').unwrap_or((p, ""));
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "expires" => c.expires = parse_date(v).or(c.expires),
            "max-age" => age = v.parse::<i64>().ok().or(age),
            "domain" => {
                let d = v.trim_start_matches('.').to_ascii_lowercase();
                if d.is_empty() {
                    continue;
                }
                if !matches!(url.host(), Some(Host::Domain(_))) || is_suffix(&d) {
                    // Only for the host itself, if it names itself, and not at all otherwise.
                    if d != host {
                        return None;
                    }
                    continue;
                }
                if !under(&host, &d) {
                    return None;
                }
                c.domain = d;
                c.host_only = false;
            }
            "path" if v.starts_with('/') => c.path = v.to_string(),
            "secure" => c.secure = true,
            "httponly" => c.http_only = true,
            "samesite" => {
                c.same_site = match v.to_ascii_lowercase().as_str() {
                    "none" => 0,
                    "strict" => 2,
                    _ => 1,
                }
            }
            _ => {}
        }
    }
    if let Some(a) = age {
        c.expires = Some(if a <= 0 { 0 } else { now().saturating_add(a) });
    }
    // Nothing is kept for longer than 400 days.
    c.expires = c.expires.map(|e| e.min(now() + 400 * 86400));
    let lower = c.name.to_ascii_lowercase();
    if (c.secure && !secure(url))
        || (c.same_site == 0 && !c.secure)
        || (lower.starts_with("__secure-") && !c.secure)
        || (lower.starts_with("__host-") && !(c.secure && c.host_only && c.path == "/"))
    {
        return None;
    }
    Some(c)
}

/// Take a `Set-Cookie` header from a response. `cross` if another site's page asked for it.
pub fn set(url: &Url, text: &str, cross: bool) {
    set_in(url, text, cross, None);
}

/// The same for what is asked for among the pages of a site, `part`, by or from another: what is kept of
/// that is kept for there alone, so that nobody is known again from one site to the next.
pub fn set_in(url: &Url, text: &str, cross: bool, part: Option<&str>) {
    let Some(mut c) = parse(url, text) else { return };
    if cross && c.same_site != 0 {
        return;
    }
    c.part = part.unwrap_or("").into();
    let mut jar = JAR.lock().unwrap();
    jar.open();
    jar.put(c);
}

/// `document.cookie = text`.
pub fn set_by_script(url: &Url, text: &str) {
    set_by_script_in(url, text, None);
}

/// The same in a frame that is a stranger among the pages of `part`.
pub fn set_by_script_in(url: &Url, text: &str, part: Option<&str>) {
    let Some(mut c) = parse(url, text).filter(|c| !c.http_only && (part.is_none() || c.same_site == 0)) else { return };
    c.part = part.unwrap_or("").into();
    let mut jar = JAR.lock().unwrap();
    jar.open();
    // What a server hid from scripts, scripts may not replace.
    if !jar.cookies.iter().any(|o| o.http_only && o.name == c.name && o.domain == c.domain && o.path == c.path && o.part == c.part) {
        jar.put(c);
    }
}

fn list(url: &Url, part: Option<&str>, take: impl Fn(&Cookie) -> bool) -> String {
    let Some(host) = url.host_str().map(|h| h.trim_end_matches('.').to_ascii_lowercase()) else { return String::new() };
    let mut jar = JAR.lock().unwrap();
    jar.open();
    let now = now();
    jar.cookies.retain(|c| c.expires.is_none_or(|e| e > now));
    let mut found: Vec<&Cookie> = jar
        .cookies
        .iter()
        .filter(|c| c.part == part.unwrap_or("") && if c.host_only { c.domain == host } else { under(&host, &c.domain) })
        .filter(|c| path_matches(url.path(), &c.path) && (!c.secure || secure(url)) && take(c))
        .collect();
    found.sort_by(|a, b| b.path.len().cmp(&a.path.len()).then(a.created.cmp(&b.created)));
    found.iter().map(|c| if c.name.is_empty() { c.value.clone() } else { format!("{}={}", c.name, c.value) }).collect::<Vec<_>>().join("; ")
}

/// The `Cookie` header for a request. `cross` if another site's page makes it, and `safe` if it
/// only takes the user to a page.
pub fn header(url: &Url, cross: bool, safe: bool) -> String {
    header_in(url, cross, safe, None)
}

/// The same for a request made among the pages of the site `part`, by or to another.
pub fn header_in(url: &Url, cross: bool, safe: bool, part: Option<&str>) -> String {
    list(url, part, |c| !cross || c.same_site == 0 || (safe && c.same_site == 1))
}

/// The cookies an address is sent, for the developer tools: name, value, and what else each says.
pub fn shown(url: &Url) -> Vec<(String, String, String)> {
    let Some(host) = url.host_str().map(|h| h.trim_end_matches('.').to_ascii_lowercase()) else { return Vec::new() };
    let mut jar = JAR.lock().unwrap();
    jar.open();
    let now = now();
    let mine = jar.cookies.iter().filter(|c| c.part.is_empty() && c.expires.is_none_or(|e| e > now) && if c.host_only { c.domain == host } else { under(&host, &c.domain) });
    mine.map(|c| {
        let mut more = vec![format!("{}{}", c.domain, c.path), c.expires.map_or("session".to_string(), |e| format!("{} days", ((e - now) as f64 / 86400.0).ceil()))];
        more.extend([(c.secure, "Secure"), (c.http_only, "HttpOnly"), (c.same_site == 1, "SameSite=Lax"), (c.same_site == 2, "SameSite=Strict")].iter().filter(|f| f.0).map(|f| f.1.to_string()));
        (c.name.clone(), c.value.clone(), more.join("; "))
    })
    .collect()
}

/// The developer tools change a cookie: the one of this name, domain and path is taken away, and with
/// `new` one of that name and value comes in its place, with all else as it was; or a new one of the page's.
pub fn write(url: &Url, at: &str, old: Option<&str>, new: Option<(&str, &str)>) -> Result<(), String> {
    let mut jar = JAR.lock().unwrap();
    jar.open();
    let was = old.and_then(|old| jar.cookies.iter().find(|c| c.part.is_empty() && c.name == old && format!("{}{}", c.domain, c.path) == at).cloned());
    let made = match (new, &was) {
        (None, _) => None,
        (Some((name, value)), was) => {
            // What is typed is a name and a value, and not the start of what else a cookie may say.
            if name.contains([';', '=']) || value.contains(';') {
                return Err("A cookie's name has no ';' or '=' in it, and its value no ';'".into());
            }
            let plain = parse(url, &format!("{name}={value}; Path=/")).ok_or("That cannot be a cookie of this page")?;
            Some(was.as_ref().map_or(plain.clone(), |w| Cookie { name: plain.name, value: plain.value, ..w.clone() }))
        }
    };
    if let Some(w) = was {
        jar.put(Cookie { expires: Some(0), ..w });
    }
    made.into_iter().for_each(|c| jar.put(c));
    Ok(())
}

/// `document.cookie`.
pub fn for_script(url: &Url) -> String {
    for_script_in(url, None)
}

/// The same in a frame that is a stranger among the pages of `part`.
pub fn for_script_in(url: &Url, part: Option<&str>) -> String {
    list(url, part, |c| !c.http_only && (part.is_none() || c.same_site == 0))
}

/// Take a `Strict-Transport-Security` header.
pub fn insist_on_https(url: &Url, text: &str) {
    let (Some(Host::Domain(host)), "https") = (url.host(), url.scheme()) else { return };
    let text = text.to_ascii_lowercase();
    let mut parts = text.split(';').map(str::trim);
    let Some(age) = parts.clone().find_map(|p| p.strip_prefix("max-age=")).and_then(|a| a.trim_matches('"').parse::<i64>().ok()) else { return };
    let subs = parts.any(|p| p == "includesubdomains");
    let mut jar = JAR.lock().unwrap();
    jar.open();
    let until = now().saturating_add(age);
    // Rewriting the file for every response would be a waste: a day's difference does not matter.
    if age > 0 && jar.https.iter().any(|h| h.0 == host && h.2 == subs && (h.1 - until).abs() < 86400) {
        return;
    }
    jar.https.retain(|h| h.0 != host);
    jar.changed_https.insert(host.to_string());
    if age > 0 {
        jar.https.push((host.to_string(), until, subs));
    }
    jar.save();
}

/// Has the site asked to be reached by HTTPS only?
pub fn https_only(url: &Url) -> bool {
    let Some(Host::Domain(host)) = url.host() else { return false };
    let mut jar = JAR.lock().unwrap();
    jar.open();
    let now = now();
    jar.https.iter().any(|h| h.1 > now && (h.0 == host || (h.2 && under(host, &h.0))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn dates_are_read_in_every_form_servers_write() {
        // The three forms of RFC 9110, which all name the same second.
        assert_eq!(parse_date("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784111777));
        assert_eq!(parse_date("Sunday, 06-Nov-94 08:49:37 GMT"), Some(784111777));
        assert_eq!(parse_date("Sun Nov  6 08:49:37 1994"), Some(784111777));
        assert_eq!(parse_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        // Two-digit years: 70 to 99 are in the 1900s, 0 to 69 in the 2000s.
        assert_eq!(parse_date("01 Jan 70 00:00:00"), Some(0));
        assert_eq!(parse_date("01 Jan 00 00:00:00"), Some(946684800));
        assert_eq!(parse_date("01-JANUARY-2000 00:00:00"), Some(946684800));
        // Leap days.
        assert_eq!(parse_date("29 Feb 2000 00:00:00"), Some(951782400));
        assert_eq!(parse_date("1 Mar 2000 00:00:00"), Some(951868800));
        assert_eq!(parse_date("1 Mar 2100 00:00:00").unwrap() - parse_date("28 Feb 2100 00:00:00").unwrap(), 86400);
        assert_eq!(parse_date("31 Dec 1969 23:59:59"), Some(-1));
        // What is not a date.
        for bad in ["", "soon", "06 Nov 1994", "32 Nov 1994 08:49:37", "0 Nov 1994 08:49:37", "06 Nov 1994 24:00:00", "06 Nov 1994 08:60:00", "06 Foo 1994 08:49:37", "06 Nov 1600 08:49:37", "08:49:37"] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
    }

    #[test]
    fn sites_are_what_one_owner_holds() {
        assert!(same_site(&at("https://www.example.co.uk/a"), &at("https://shop.example.co.uk/b")));
        assert!(!same_site(&at("https://one.co.uk/"), &at("https://two.co.uk/")));
        assert!(same_site(&at("https://a.b.example.com/"), &at("https://example.com/")));
        assert!(!same_site(&at("https://example.com/"), &at("https://example.org/")));
        // Anyone can have a name under these, so each is a site of its own.
        assert!(!same_site(&at("https://one.github.io/"), &at("https://two.github.io/")));
        assert!(same_site(&at("https://x.one.github.io/"), &at("https://one.github.io/")));
        // The scheme is part of the site.
        assert!(!same_site(&at("http://example.com/"), &at("https://example.com/")));
        assert!(same_site(&at("http://127.0.0.1:1/"), &at("http://127.0.0.1:2/")));
        assert!(!same_site(&at("http://127.0.0.1/"), &at("http://127.0.0.2/")));
        assert!(!same_site(&at("data:text/plain,a"), &at("data:text/plain,a")));
        assert_eq!(site(&at("https://www.example.co.uk/x")), "example.co.uk");
        assert_eq!(site(&at("https://deep.er.example.com/x")), "example.com");
        assert_eq!(site(&at("http://127.0.0.1:8080/")), "127.0.0.1");
        assert_eq!(site(&at("about:blank")), "about");
    }

    #[test]
    fn a_cookie_goes_to_its_path_and_below() {
        let u = |p: &str| at(&format!("http://paths.cookie.test{p}"));
        set(&u("/a/b/c"), "deep=1", false);
        set(&u("/top"), "top=1", false);
        set(&u("/a/b/c"), "named=1; Path=/a", false);
        // A path that does not start with a slash is not one: the default is used.
        set(&u("/q/r"), "odd=1; Path=q", false);
        assert_eq!(header(&u("/a/b/c"), false, true), "deep=1; named=1; top=1");
        assert_eq!(header(&u("/a/b"), false, true), "deep=1; named=1; top=1");
        assert_eq!(header(&u("/a/b/"), false, true), "deep=1; named=1; top=1");
        // "/a/bc" is not under "/a/b".
        assert_eq!(header(&u("/a/bc"), false, true), "named=1; top=1");
        assert_eq!(header(&u("/a"), false, true), "named=1; top=1");
        assert_eq!(header(&u("/ab"), false, true), "top=1");
        assert_eq!(header(&u("/q/x"), false, true), "odd=1; top=1");
        assert_eq!(header(&u("/"), false, true), "top=1");
    }

    #[test]
    fn a_cookie_goes_to_its_host_or_its_domain() {
        let www = at("http://www.domains.test/");
        let other = at("http://other.domains.test/");
        let apex = at("http://domains.test/");
        set(&www, "host=1", false);
        set(&www, "wide=1; Domain=.Domains.Test", false);
        // Not for a domain the host is not under, nor one that only ends the same.
        set(&www, "stolen=1; Domain=elsewhere.test", false);
        set(&www, "near=1; Domain=mains.test", false);
        set(&www, "below=1; Domain=sub.www.domains.test", false);
        assert_eq!(header(&www, false, true), "host=1; wide=1");
        assert_eq!(header(&other, false, true), "wide=1");
        assert_eq!(header(&apex, false, true), "wide=1");
        assert_eq!(header(&at("http://xdomains.test/"), false, true), "");
        // Nor for everyone under a name anyone can register under.
        set(&at("http://www.wide.co.uk/"), "all=1; Domain=co.uk", false);
        set(&at("http://www.wide.co.uk/"), "all=1; Domain=uk", false);
        assert_eq!(header(&at("http://www.wide.co.uk/"), false, true), "");
        assert_eq!(header(&at("http://other.co.uk/"), false, true), "");
        // An address in numbers has no domain above it, but may name itself.
        set(&at("http://10.9.8.7/"), "up=1; Domain=9.8.7", false);
        set(&at("http://10.9.8.7/"), "self=1; Domain=10.9.8.7", false);
        assert_eq!(header(&at("http://10.9.8.7/"), false, true), "self=1");
        // Hosts are compared without regard to case or a closing dot.
        assert_eq!(header(&at("http://WWW.domains.test./"), false, true), "host=1; wide=1");
    }

    #[test]
    fn secure_cookies_keep_to_https() {
        let plain = at("http://secure.cookie.test/");
        let safe = at("https://secure.cookie.test/");
        set(&plain, "a=1; Secure", false);
        assert_eq!(header(&safe, false, true), "");
        set(&safe, "a=2; Secure", false);
        set(&safe, "b=3", false);
        assert_eq!(header(&safe, false, true), "a=2; b=3");
        assert_eq!(header(&plain, false, true), "b=3");
        // SameSite=None is only for secure cookies.
        set(&safe, "n=1; SameSite=None", false);
        assert_eq!(header(&safe, false, true), "a=2; b=3");
        // The prefixes promise how a cookie was set.
        set(&safe, "__Secure-x=1", false);
        set(&safe, "__Host-x=1; Secure; Path=/; Domain=secure.cookie.test", false);
        set(&at("https://secure.cookie.test/dir/page"), "__Host-y=1; Secure", false);
        set(&safe, "__Host-z=1; Secure; Path=/dir", false);
        assert_eq!(header(&safe, false, true), "a=2; b=3");
        set(&safe, "__secure-ok=1; Secure", false);
        set(&safe, "__Host-ok=1; Secure; Path=/", false);
        assert_eq!(header(&safe, false, true), "a=2; b=3; __secure-ok=1; __Host-ok=1");
        // This machine is trusted without HTTPS.
        set(&at("http://[::1]:9/"), "l=1; Secure", false);
        assert_eq!(header(&at("http://[::1]:9/"), false, true), "l=1");
    }

    #[test]
    fn cookies_end_when_they_say() {
        let u = at("http://ages.cookie.test/");
        set(&u, "a=1; Max-Age=100", false);
        set(&u, "b=1; Expires=Wed, 01 Jan 3000 00:00:00 GMT", false);
        set(&u, "c=1; Max-Age=0", false);
        set(&u, "d=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT", false);
        // Max-Age wins over Expires, whichever comes first.
        set(&u, "e=1; Max-Age=100; Expires=Thu, 01 Jan 1970 00:00:00 GMT", false);
        set(&u, "f=1; Expires=Wed, 01 Jan 3000 00:00:00 GMT; Max-Age=-1", false);
        // A date that cannot be read is no date: the cookie lasts the session.
        set(&u, "g=1; Expires=whenever", false);
        assert_eq!(header(&u, false, true), "a=1; b=1; e=1; g=1");
        // Setting it again replaces it; an old date takes it away.
        set(&u, "a=2", false);
        set(&u, "b=; Expires=Thu, 01 Jan 1970 00:00:00 GMT", false);
        set(&u, "g=1; Max-Age=0", false);
        let mut left: Vec<String> = header(&u, false, true).split("; ").map(str::to_string).collect();
        left.sort();
        assert_eq!(left, ["a=2", "e=1"]);
        // Nothing is kept for more than 400 days.
        let jar = JAR.lock().unwrap();
        let e = |n: &str| jar.cookies.iter().find(|c| c.domain == "ages.cookie.test" && c.name == n).unwrap().expires;
        assert_eq!(e("a"), None);
        assert!(e("e").is_some_and(|e| (e - now() - 100).abs() < 5));
        drop(jar);
        set(&u, "h=1; Expires=Wed, 01 Jan 3000 00:00:00 GMT", false);
        let jar = JAR.lock().unwrap();
        let h = jar.cookies.iter().find(|c| c.domain == "ages.cookie.test" && c.name == "h").unwrap().expires.unwrap();
        assert!((h - now() - 400 * 86400).abs() < 5);
    }

    #[test]
    fn scripts_see_what_is_not_hidden_from_them() {
        let u = at("http://script.cookie.test/dir/page");
        set(&u, "hidden=1; HttpOnly; Path=/", false);
        set(&u, "shown=1; Path=/", false);
        assert_eq!(for_script(&u), "shown=1");
        assert_eq!(header(&u, false, true), "hidden=1; shown=1");
        // A script can neither hide a cookie nor replace a hidden one.
        set_by_script(&u, "mine=1; HttpOnly");
        set_by_script(&u, "hidden=2; Path=/");
        set_by_script(&u, "shown=2; Path=/");
        set_by_script(&u, "  spaced  =  out  ");
        assert_eq!(header(&u, false, true), "spaced=out; hidden=1; shown=2");
        assert_eq!(for_script(&u), "spaced=out; shown=2");
        // A cookie without a name is its value alone; one without either is nothing.
        let v = at("http://nameless.cookie.test/");
        set_by_script(&v, "bare");
        set_by_script(&v, "=");
        set_by_script(&v, "");
        set_by_script(&v, "ctl=a\u{1}b");
        assert_eq!(for_script(&v), "bare");
        set_by_script(&v, "=also");
        assert_eq!(for_script(&v), "also");
        set_by_script(&v, &format!("big={}", "x".repeat(4096)));
        set_by_script(&v, &format!("fits={}", "x".repeat(4092)));
        assert_eq!(for_script(&v).len(), "also; fits=".len() + 4092);
        assert_eq!(for_script(&at("data:text/html,x")), "");
    }

    #[test]
    fn other_sites_get_only_what_they_may() {
        let u = at("https://samesite.cookie.test/");
        set(&u, "lax=1; SameSite=Lax", false);
        set(&u, "strict=1; SameSite=Strict", false);
        set(&u, "none=1; SameSite=None; Secure", false);
        set(&u, "unsaid=1", false);
        set(&u, "odd=1; SameSite=Sometimes", false);
        assert_eq!(header(&u, false, false), "lax=1; strict=1; none=1; unsaid=1; odd=1");
        // Another site's page asking for a picture or posting a form: only what said None.
        assert_eq!(header(&u, true, false), "none=1");
        // A link followed from another site: all but the strict.
        assert_eq!(header(&u, true, true), "lax=1; none=1; unsaid=1; odd=1");
        // What comes back to another site's page is kept only if it says None.
        let v = at("https://third.cookie.test/");
        set(&v, "kept=1; SameSite=None; Secure", true);
        set(&v, "dropped=1", true);
        set(&v, "dropped2=1; SameSite=Strict", true);
        assert_eq!(header(&v, false, false), "kept=1");
    }

    #[test]
    fn sites_can_insist_on_https() {
        let plain = at("http://hsts.test/");
        let safe = at("https://hsts.test/");
        let sub = at("http://www.hsts.test/");
        assert!(!https_only(&plain));
        // Said over plain HTTP it means nothing: anyone on the way could have said it.
        insist_on_https(&plain, "max-age=31536000");
        assert!(!https_only(&plain));
        insist_on_https(&safe, "includeSubDomains");
        insist_on_https(&safe, "max-age=soon");
        assert!(!https_only(&plain));
        insist_on_https(&safe, "Max-Age=\"31536000\"");
        assert!(https_only(&plain));
        assert!(!https_only(&sub));
        assert!(!https_only(&at("http://nothsts.test/")));
        insist_on_https(&safe, "max-age=31536000 ; IncludeSubDomains");
        assert!(https_only(&sub) && https_only(&plain));
        assert_eq!(JAR.lock().unwrap().https.iter().filter(|h| h.0 == "hsts.test").count(), 1);
        // An age of nothing takes the promise back.
        insist_on_https(&safe, "max-age=0; includeSubDomains");
        assert!(!https_only(&plain) && !https_only(&sub));
        // Addresses in numbers make no such promises.
        insist_on_https(&at("https://127.0.0.1/"), "max-age=31536000");
        assert!(!https_only(&at("http://127.0.0.1/")));
    }

    #[test]
    fn a_short_promise_of_https_can_be_taken_back() {
        let safe = at("https://short.hsts.test/");
        insist_on_https(&safe, "max-age=600");
        assert!(https_only(&safe));
        insist_on_https(&safe, "max-age=0");
        assert!(!https_only(&safe));
    }

    #[test]
    fn what_is_written_to_disk_is_what_lasts() {
        let u = at("http://disk.cookie.test/");
        let mut jar = Jar { read: true, ..Jar::default() };
        jar.put(parse(&u, "session=1").unwrap());
        jar.put(parse(&u, "kept=\"a b\"; Max-Age=1000; HttpOnly").unwrap());
        jar.https.push(("disk.test".into(), now() + 50, true));
        jar.https.push(("old.test".into(), now() - 50, true));
        let v: serde_json::Value = serde_json::from_str(&jar.json()).unwrap();
        assert_eq!(v["cookies"].as_array().unwrap().len(), 1);
        assert_eq!(v["cookies"][0][0], "kept");
        assert_eq!(v["cookies"][0][1], "\"a b\"");
        assert_eq!(v["cookies"][0][7], true);
        assert_eq!(v["https"].as_array().unwrap().len(), 1);
        assert_eq!(v["https"][0][0], "disk.test");
    }

    #[test]
    fn windows_keep_what_others_wrote() {
        let u = at("http://windows.cookie.test/");
        let dir = std::env::temp_dir().join(format!("swish-cookies-{}", std::process::id()));
        let jar = || Jar { read: true, ..Jar::default() };
        let (mut one, mut two) = (jar(), jar());
        let names = |j: &Jar| {
            let mut n: Vec<String> = j.cookies.iter().map(|c| format!("{}={}", c.name, c.value)).collect();
            n.sort();
            n.join(" ")
        };
        // The clock of a file system may be coarse: a file written again is taken for new.
        let fresh = |j: &mut Jar| {
            j.seen = None;
            j.look(&dir);
        };
        one.put(parse(&u, "a=1; Max-Age=1000").unwrap());
        one.write(&dir).unwrap();
        fresh(&mut two);
        assert_eq!(names(&two), "a=1");
        // Each writes something of its own, and neither loses the other's.
        one.put(parse(&u, "b=1; Max-Age=1000").unwrap());
        one.put(parse(&u, "mine=1").unwrap());
        two.put(parse(&u, "c=1; Max-Age=1000").unwrap());
        two.https.push(("windows.test".into(), now() + 50, false));
        two.changed_https.insert("windows.test".into());
        one.write(&dir).unwrap();
        two.seen = None;
        two.write(&dir).unwrap();
        fresh(&mut one);
        assert_eq!(names(&two), "a=1 b=1 c=1");
        assert_eq!(names(&one), "a=1 b=1 c=1 mine=1", "what goes with the browser stays in its window");
        assert_eq!(one.https.len(), 1);
        // What one takes away or changes is so for the other, whatever that one held before.
        one.put(parse(&u, "a=1; Max-Age=0").unwrap());
        one.put(parse(&u, "b=2; Max-Age=1000").unwrap());
        one.write(&dir).unwrap();
        two.seen = None;
        two.put(parse(&u, "d=1; Max-Age=1000").unwrap());
        two.write(&dir).unwrap();
        assert_eq!(names(&two), "b=2 c=1 d=1");
        // A file that is spoilt takes nothing away.
        std::fs::write(dir.join("cookies.json"), "{").unwrap();
        fresh(&mut two);
        assert_eq!(names(&two), "b=2 c=1 d=1");
        for f in ["cookies.json", "cookies.lock"] {
            std::fs::remove_file(dir.join(f)).unwrap();
        }
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn a_site_keeps_only_so_many() {
        let u = at("http://many.cookie.test/");
        let mut jar = Jar { read: true, ..Jar::default() };
        for i in 0..200 {
            jar.put(parse(&u, &format!("c{i}=1")).unwrap());
        }
        assert_eq!(jar.cookies.len(), 180);
        // The oldest went first.
        assert_eq!(jar.cookies[0].name, "c20");
        assert_eq!(jar.cookies[179].name, "c199");
    }
}
