//! Files already fetched, kept on disk for as long as their servers allow.

use crate::cookies::{now, parse_date, PERSIST};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use url::Url;

const MOST: u64 = 250 * 1024 * 1024;
const LARGEST: usize = 24 * 1024 * 1024;

pub struct Entry {
    pub url: Url,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub bytes: Vec<u8>,
    stored: i64,
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|h| h.0 == name).map(|h| h.1.as_str())
}

fn directive(headers: &[(String, String)], name: &str) -> Option<String> {
    headers.iter().filter(|h| h.0 == "cache-control").flat_map(|h| h.1.split(',')).find_map(|d| {
        let (k, v) = d.split_once('=').unwrap_or((d, ""));
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim().trim_matches('"').to_string())
    })
}

fn dir() -> Option<PathBuf> {
    if !PERSIST.load(Ordering::Relaxed) {
        return None;
    }
    Some(crate::ext::profile_dir()?.join("cache"))
}

/// The file for an address as one site sees it. Keeping sites apart stops them from finding out
/// what the user has looked at elsewhere.
fn file(key: &str) -> Option<PathBuf> {
    let hash = ring::digest::digest(&ring::digest::SHA256, key.as_bytes());
    let name: String = hash.as_ref()[..20].iter().map(|b| format!("{b:02x}")).collect();
    Some(dir()?.join(&name[..2]).join(name))
}

impl Entry {
    /// May it be used without asking the server?
    pub fn fresh(&self) -> bool {
        let h = &self.headers;
        if directive(h, "no-cache").is_some() {
            return false;
        }
        let date = header(h, "date").and_then(parse_date).unwrap_or(self.stored);
        let life = if let Some(a) = directive(h, "max-age").and_then(|a| a.parse::<i64>().ok()) {
            a
        } else if let Some(e) = header(h, "expires") {
            parse_date(e).map_or(0, |e| e - date)
        } else if let Some(m) = header(h, "last-modified").and_then(parse_date) {
            // Nothing said: a tenth of the time it has gone unchanged, but at most a day.
            ((date - m) / 10).min(86400)
        } else {
            0
        };
        let age = header(h, "age").and_then(|a| a.trim().parse::<i64>().ok()).unwrap_or(0);
        now() - self.stored + age < life
    }

    /// The headers that ask the server whether it has changed.
    pub fn questions(&self) -> Vec<(&'static str, &str)> {
        let tag = header(&self.headers, "etag").map(|t| ("If-None-Match", t));
        tag.into_iter().chain(header(&self.headers, "last-modified").map(|m| ("If-Modified-Since", m))).collect()
    }

    /// The server says it is unchanged: take its new headers.
    pub fn renew(&mut self, key: &str, headers: &[(String, String)]) {
        for (k, v) in headers.iter().filter(|h| !matches!(h.0.as_str(), "content-length" | "content-encoding" | "transfer-encoding" | "set-cookie")) {
            self.headers.retain(|h| h.0 != *k);
            self.headers.push((k.clone(), v.clone()));
        }
        self.stored = now();
        self.write(key);
    }

    fn write(&self, key: &str) {
        let Some(path) = file(key) else { return };
        let head = serde_json::json!([key, self.url.as_str(), self.content_type, self.headers, self.stored]).to_string();
        let mut out = Vec::with_capacity(head.len() + 1 + self.bytes.len());
        out.extend_from_slice(head.as_bytes());
        out.push(b'\n');
        out.extend_from_slice(&self.bytes);
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let part = path.with_extension(format!("{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        if std::fs::write(&part, out).is_err() || std::fs::rename(&part, &path).is_err() {
            let _ = std::fs::remove_file(&part);
        }
    }
}

pub fn get(key: &str) -> Option<Entry> {
    let data = std::fs::read(file(key)?).ok()?;
    let line = data.iter().position(|&b| b == b'\n')?;
    let v: serde_json::Value = serde_json::from_slice(&data[..line]).ok()?;
    if v[0].as_str() != Some(key) {
        return None;
    }
    Some(Entry {
        url: Url::parse(v[1].as_str()?).ok()?,
        content_type: v[2].as_str()?.to_string(),
        headers: serde_json::from_value(v[3].clone()).ok()?,
        stored: v[4].as_i64()?,
        bytes: data[line + 1..].to_vec(),
    })
}

/// Keep a successful response, if its server lets us.
pub fn put(key: &str, r: &crate::net::Resource) {
    if r.status != 200 || r.bytes.len() > LARGEST || dir().is_none() || directive(&r.headers, "no-store").is_some() {
        return;
    }
    let varies = r.headers.iter().filter(|h| h.0 == "vary").flat_map(|h| h.1.split(',')).any(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "accept-encoding" | "origin" | "user-agent" | "accept" | "accept-language"));
    let headers: Vec<(String, String)> = r.headers.iter().filter(|h| h.0 != "set-cookie").cloned().collect();
    let e = Entry { url: r.url.clone(), content_type: r.content_type.clone(), headers, bytes: Vec::new(), stored: now() };
    if varies || !(e.fresh() || !e.questions().is_empty()) {
        return;
    }
    Entry { bytes: r.bytes.clone(), ..e }.write(key);
    static TIDIED: AtomicBool = AtomicBool::new(false);
    if !TIDIED.swap(true, Ordering::Relaxed) {
        std::thread::spawn(tidy);
    }
}

/// Once a session: if the cache has grown too large, drop what was stored longest ago.
fn tidy() {
    let Some(dir) = dir() else { return };
    let mut files = Vec::new();
    for sub in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(sub.path()).into_iter().flatten().flatten() {
            if let Ok(m) = f.metadata() {
                files.push((m.modified().ok(), m.len(), f.path()));
            }
        }
    }
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= MOST {
        return;
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, len, path) in files {
        if total <= MOST / 4 * 3 {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A response kept `ago` seconds back, with these headers.
    fn kept(ago: i64, headers: &[(&str, &str)]) -> Entry {
        Entry { url: Url::parse("http://cache.test/").unwrap(), content_type: String::new(), headers: headers.iter().map(|h| (h.0.to_string(), h.1.to_string())).collect(), bytes: Vec::new(), stored: now() - ago }
    }

    #[test]
    fn a_response_is_fresh_for_as_long_as_it_says() {
        assert!(kept(10, &[("cache-control", "max-age=60")]).fresh());
        assert!(!kept(100, &[("cache-control", "max-age=60")]).fresh());
        assert!(kept(10, &[("cache-control", "public, Max-Age=\"60\"")]).fresh());
        assert!(!kept(0, &[("cache-control", "max-age=0")]).fresh());
        // Time spent in other caches on the way counts.
        assert!(!kept(10, &[("cache-control", "max-age=60"), ("age", "55")]).fresh());
        assert!(kept(10, &[("cache-control", "max-age=60"), ("age", " 5 ")]).fresh());
        // "no-cache" means ask every time, however long it would last.
        assert!(!kept(10, &[("cache-control", "max-age=60, no-cache")]).fresh());
        assert!(!kept(10, &[("cache-control", "max-age=60"), ("cache-control", "no-cache")]).fresh());
        // max-age wins over Expires.
        assert!(kept(10, &[("cache-control", "max-age=60"), ("expires", "Thu, 01 Jan 1970 00:00:00 GMT")]).fresh());
        assert!(!kept(100, &[("cache-control", "max-age=60"), ("expires", "Wed, 01 Jan 3000 00:00:00 GMT")]).fresh());
        // Nothing said, nothing assumed.
        assert!(!kept(0, &[]).fresh());
        assert!(!kept(0, &[("etag", "\"a\"")]).fresh());
    }

    #[test]
    fn expires_counts_from_the_date_the_server_gave() {
        let h = [("date", "Sun, 06 Nov 1994 08:49:37 GMT"), ("expires", "Sun, 06 Nov 1994 08:59:37 GMT")];
        assert!(kept(10, &h).fresh());
        assert!(!kept(700, &h).fresh());
        assert!(kept(10, &[("expires", "Wed, 01 Jan 3000 00:00:00 GMT")]).fresh());
        // A date that cannot be read, such as "0", has passed.
        assert!(!kept(0, &[("expires", "0")]).fresh());
        assert!(!kept(0, &[("expires", "-1"), ("last-modified", "Sun, 06 Nov 1994 08:49:37 GMT")]).fresh());
    }

    #[test]
    fn unchanged_for_long_is_trusted_for_a_while() {
        // Unchanged for 1000 seconds when served: good for 100.
        let h = [("date", "Sun, 06 Nov 1994 08:49:37 GMT"), ("last-modified", "Sun, 06 Nov 1994 08:32:57 GMT")];
        assert!(kept(50, &h).fresh());
        assert!(!kept(150, &h).fresh());
        // But never for more than a day.
        let old = [("date", "Sun, 06 Nov 1994 08:49:37 GMT"), ("last-modified", "Sun, 06 Nov 1984 08:49:37 GMT")];
        assert!(kept(86000, &old).fresh());
        assert!(!kept(87000, &old).fresh());
    }

    #[test]
    fn the_server_is_asked_whether_it_changed() {
        assert_eq!(kept(0, &[("etag", "W/\"v1\""), ("last-modified", "Sun, 06 Nov 1994 08:49:37 GMT")]).questions(), [("If-None-Match", "W/\"v1\""), ("If-Modified-Since", "Sun, 06 Nov 1994 08:49:37 GMT")]);
        assert_eq!(kept(0, &[("last-modified", "x")]).questions(), [("If-Modified-Since", "x")]);
        assert!(kept(0, &[("cache-control", "max-age=5")]).questions().is_empty());
    }

    #[test]
    fn an_unchanged_response_takes_the_new_headers() {
        let mut e = kept(1000, &[("cache-control", "max-age=60"), ("etag", "\"a\""), ("content-length", "5"), ("x-kept", "1")]);
        assert!(!e.fresh());
        let new = [("cache-control", "max-age=90"), ("content-length", "0"), ("set-cookie", "a=1"), ("x-new", "2")].map(|h| (h.0.to_string(), h.1.to_string()));
        e.renew("cache test key", &new);
        assert!(e.fresh());
        let get = |n: &str| header(&e.headers, n).map(str::to_string);
        assert_eq!(get("cache-control").as_deref(), Some("max-age=90"));
        assert_eq!(e.headers.iter().filter(|h| h.0 == "cache-control").count(), 1);
        // The body is the old one, so what describes the body stays.
        assert_eq!(get("content-length").as_deref(), Some("5"));
        assert_eq!(get("set-cookie"), None);
        assert_eq!((get("x-kept").as_deref(), get("x-new").as_deref(), get("etag").as_deref()), (Some("1"), Some("2"), Some("\"a\"")));
    }
}
