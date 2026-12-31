//! Cookies, and the other things sites ask to be remembered by: which of them insist on HTTPS.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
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
}

#[derive(Default)]
struct Jar {
    read: bool,
    cookies: Vec<Cookie>,
    /// Host, until when, and whether hosts under it are meant too.
    https: Vec<(String, i64, bool)>,
    /// A write to disk is on its way.
    saving: bool,
}

static JAR: Mutex<Jar> = Mutex::new(Jar { read: false, cookies: Vec::new(), https: Vec::new(), saving: false });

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

impl Jar {
    fn open(&mut self) {
        if self.read {
            return;
        }
        self.read = true;
        if !PERSIST.load(Ordering::Relaxed) {
            return;
        }
        let Some(text) = crate::ext::profile_dir().and_then(|d| std::fs::read_to_string(d.join("cookies.json")).ok()) else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
        for c in v["cookies"].as_array().into_iter().flatten() {
            self.cookies.push(Cookie {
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
            });
        }
        for h in v["https"].as_array().into_iter().flatten() {
            self.https.push((text(&h[0]), h[1].as_i64().unwrap_or(0), h[2].as_bool().unwrap_or(false)));
        }
    }

    fn json(&self) -> String {
        let now = now();
        let cookies: Vec<serde_json::Value> = self
            .cookies
            .iter()
            .filter(|c| c.expires.is_some_and(|e| e > now))
            .map(|c| serde_json::json!([c.name, c.value, c.domain, c.host_only, c.path, c.expires, c.secure, c.http_only, c.same_site, c.created]))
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
        let old = self.cookies.iter().position(|o| o.name == c.name && o.domain == c.domain && o.path == c.path && o.host_only == c.host_only);
        let created = old.map_or(c.created, |i| self.cookies.remove(i).created);
        if c.expires.is_none_or(|e| e > now()) {
            self.cookies.push(Cookie { created, ..c });
            // Each site may keep only so many; the oldest go first.
            let last = self.cookies.len() - 1;
            let domain = self.cookies[last].domain.clone();
            if self.cookies.iter().filter(|c| c.domain == domain).count() > 180 {
                if let Some(i) = self.cookies.iter().position(|c| c.domain == domain) {
                    self.cookies.remove(i);
                }
            }
            if self.cookies.len() > 3000 {
                self.cookies.remove(0);
            }
        }
        self.save();
    }
}

/// Write what is to be kept to disk now.
pub fn flush() {
    if !PERSIST.load(Ordering::Relaxed) {
        return;
    }
    let text = {
        let mut jar = JAR.lock().unwrap();
        if !jar.saving {
            return;
        }
        jar.saving = false;
        jar.json()
    };
    if let Some(dir) = crate::ext::profile_dir() {
        let _ = std::fs::create_dir_all(&dir);
        let part = dir.join("cookies.json.part");
        if std::fs::write(&part, text).is_ok() {
            let _ = std::fs::rename(&part, dir.join("cookies.json"));
        }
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
    let mut c = Cookie { name: name.into(), value: value.into(), domain: host.clone(), host_only: true, path: default_path, expires: None, secure: false, http_only: false, same_site: 1, created: now() };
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
    let Some(c) = parse(url, text) else { return };
    if cross && c.same_site != 0 {
        return;
    }
    let mut jar = JAR.lock().unwrap();
    jar.open();
    jar.put(c);
}

/// `document.cookie = text`.
pub fn set_by_script(url: &Url, text: &str) {
    let Some(c) = parse(url, text).filter(|c| !c.http_only) else { return };
    let mut jar = JAR.lock().unwrap();
    jar.open();
    // What a server hid from scripts, scripts may not replace.
    if !jar.cookies.iter().any(|o| o.http_only && o.name == c.name && o.domain == c.domain && o.path == c.path) {
        jar.put(c);
    }
}

fn list(url: &Url, take: impl Fn(&Cookie) -> bool) -> String {
    let Some(host) = url.host_str().map(|h| h.trim_end_matches('.').to_ascii_lowercase()) else { return String::new() };
    let mut jar = JAR.lock().unwrap();
    jar.open();
    let now = now();
    jar.cookies.retain(|c| c.expires.is_none_or(|e| e > now));
    let mut found: Vec<&Cookie> = jar
        .cookies
        .iter()
        .filter(|c| if c.host_only { c.domain == host } else { under(&host, &c.domain) })
        .filter(|c| path_matches(url.path(), &c.path) && (!c.secure || secure(url)) && take(c))
        .collect();
    found.sort_by(|a, b| b.path.len().cmp(&a.path.len()).then(a.created.cmp(&b.created)));
    found.iter().map(|c| if c.name.is_empty() { c.value.clone() } else { format!("{}={}", c.name, c.value) }).collect::<Vec<_>>().join("; ")
}

/// The `Cookie` header for a request. `cross` if another site's page makes it, and `safe` if it
/// only takes the user to a page.
pub fn header(url: &Url, cross: bool, safe: bool) -> String {
    list(url, |c| !cross || c.same_site == 0 || (safe && c.same_site == 1))
}

/// The cookies an address is sent, for the developer tools: name, value, and what else each says.
pub fn shown(url: &Url) -> Vec<(String, String, String)> {
    let Some(host) = url.host_str().map(|h| h.trim_end_matches('.').to_ascii_lowercase()) else { return Vec::new() };
    let mut jar = JAR.lock().unwrap();
    jar.open();
    let now = now();
    let mine = jar.cookies.iter().filter(|c| c.expires.is_none_or(|e| e > now) && if c.host_only { c.domain == host } else { under(&host, &c.domain) });
    mine.map(|c| {
        let mut more = vec![format!("{}{}", c.domain, c.path), c.expires.map_or("session".to_string(), |e| format!("{} days", ((e - now) as f64 / 86400.0).ceil()))];
        more.extend([(c.secure, "Secure"), (c.http_only, "HttpOnly"), (c.same_site == 1, "SameSite=Lax"), (c.same_site == 2, "SameSite=Strict")].iter().filter(|f| f.0).map(|f| f.1.to_string()));
        (c.name.clone(), c.value.clone(), more.join("; "))
    })
    .collect()
}

/// `document.cookie`.
pub fn for_script(url: &Url) -> String {
    list(url, |c| !c.http_only)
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
    if jar.https.iter().any(|h| h.0 == host && h.2 == subs && (h.1 - until).abs() < 86400) {
        return;
    }
    jar.https.retain(|h| h.0 != host);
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
