//! What is fetched to be kept and not shown: files put in the Downloads folder, and the list of
//! them in the profile folder, shown at `about:downloads`.
use crate::net::Resource;
use serde_json::{json, Value};
use std::path::PathBuf;
use url::Url;

/// No more downloads are remembered than this.
const MOST: usize = 500;

/// A file that was kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub name: String,
    pub path: PathBuf,
    pub from: String,
    /// Seconds since 1970.
    pub at: i64,
    pub size: u64,
}

#[cfg(test)]
thread_local! {
    /// Tests keep their list to themselves, and off the disk; their files go where they say.
    static LIST: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static FOLDER: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Where files are kept: `SWISH_DOWNLOADS`, or the Downloads folder of the user.
pub fn folder() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(f) = FOLDER.with(|f| f.borrow().clone()) {
        return Some(f);
    }
    // And never among the user's own files.
    #[cfg(test)]
    return Some(std::env::temp_dir().join("swish-test-downloads"));
    #[cfg(not(test))]
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    #[cfg(not(test))]
    env("SWISH_DOWNLOADS").or_else(|| Some(env(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?.join("Downloads")))
}

/// Is this something to keep, not to show? What its server says is an attachment, and what there
/// is no way to show: archives, programs, documents of other makers, sound and film.
pub fn wanted(r: &Resource) -> bool {
    if !matches!(r.url.scheme(), "http" | "https") || !(200..300).contains(&r.status) {
        return false;
    }
    if disposition(&r.headers).is_some_and(|d| d.trim_start().to_ascii_lowercase().starts_with("attachment")) {
        return true;
    }
    // A PDF is shown by the viewer built in.
    if crate::pdf::view::shows(r) {
        return false;
    }
    let ty = r.content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    !(ty.is_empty() || ty.starts_with("text/") || ty.starts_with("image/") || ty.starts_with("multipart/") || ["html", "xml", "json", "javascript", "ecmascript"].iter().any(|k| ty.contains(k)))
}

fn disposition(headers: &[(String, String)]) -> Option<&str> {
    headers.iter().find(|h| h.0.eq_ignore_ascii_case("content-disposition")).map(|h| h.1.as_str())
}

/// The bytes that `%41` and the like stand for.
pub(crate) fn unpercent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |k: usize| b.get(k).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A parameter of a header value: `filename="a b.txt"` or `filename=a.txt`.
fn param(header: &str, name: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let (start, end) = (from + at, from + at + name.len());
        from = end;
        // The whole name, not the end of another, and an equals sign after it.
        if start > 0 && !matches!(lower.as_bytes()[start - 1], b';' | b' ' | b'\t') {
            continue;
        }
        let rest = header[end..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        return Some(match rest.strip_prefix('"') {
            Some(quoted) => {
                let mut out = String::new();
                let mut chars = quoted.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => out.extend(chars.next()),
                        c => out.push(c),
                    }
                }
                out
            }
            None => rest.split(';').next().unwrap_or("").trim().to_string(),
        });
    }
    None
}

/// A name that is safe to give a file in any folder: no path, nothing a system forbids.
fn safe(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut out: String = last.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    out = out.trim().trim_end_matches(['.', ' ']).trim_start_matches('.').to_string();
    if out.chars().count() > 150 {
        // Keep the ending, which says what the file is.
        let ext: String = out.rsplit('.').next().filter(|e| e.len() < 12 && out.contains('.')).map(|e| format!(".{e}")).unwrap_or_default();
        out = out.chars().take(150 - ext.chars().count()).collect::<String>() + &ext;
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if device {
        out.insert(0, '_');
    }
    out
}

/// The ending files of a type usually have.
fn ending(content_type: &str) -> &'static str {
    match content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "application/gzip" | "application/x-gzip" => "gz",
        "application/json" => "json",
        "application/msword" => "doc",
        "application/x-msdownload" => "exe",
        "application/x-tar" => "tar",
        "application/x-7z-compressed" => "7z",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "audio/wav" | "audio/x-wav" => "wav",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "text/html" => "html",
        "text/plain" => "txt",
        "text/css" => "css",
        "text/csv" => "csv",
        _ => "",
    }
}

/// What to call the file: the name its server gives it, or the end of its address.
pub fn name_for(url: &Url, headers: &[(String, String)], content_type: &str) -> String {
    let given = disposition(headers).and_then(|d| {
        // The form that says its encoding wins: filename*=UTF-8''na%C3%AFve.txt
        let star = param(d, "filename*").and_then(|v| {
            let mut parts = v.splitn(3, '\'');
            let (charset, _, value) = (parts.next()?, parts.next()?, parts.next()?);
            charset.eq_ignore_ascii_case("utf-8").then(|| unpercent(value))
        });
        star.or_else(|| param(d, "filename"))
    });
    let mut name = given.map(|n| safe(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| {
        let last = url.path_segments().and_then(|s| s.filter(|p| !p.is_empty()).next_back()).map(unpercent).unwrap_or_default();
        let last = safe(&last);
        if last.is_empty() { safe(url.host_str().unwrap_or("download")) } else { last }
    });
    if name.is_empty() {
        name = "download".to_string();
    }
    let ext = ending(content_type);
    if !name.contains('.') && !ext.is_empty() {
        name = format!("{name}.{ext}");
    }
    name
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Write down that a file was made with what came from an address.
fn noted(path: PathBuf, size: usize, from: &Url) -> Kept {
    let mut from = from.clone();
    let _ = from.set_username("");
    let _ = from.set_password(None);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kept = Kept { name, path, from: from.to_string(), at: now(), size: size as u64 };
    note(&kept);
    kept
}

/// Put bytes in the Downloads folder under a name no file there has yet, and write it down.
pub fn save(name: &str, bytes: &[u8], from: &Url) -> Result<Kept, String> {
    use std::io::Write;
    let dir = folder().ok_or("There is no Downloads folder to keep the file in")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = Some(safe(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "download".to_string());
    let (stem, ext) = match name.rfind('.').filter(|&i| i > 0) {
        Some(i) => (&name[..i], &name[i..]),
        None => (name.as_str(), ""),
    };
    for n in 0..10_000 {
        let called = if n == 0 { name.clone() } else { format!("{stem} ({n}){ext}") };
        let path = dir.join(&called);
        // Never over a file that is there: another download, or something of the user's.
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(bytes) {
                    drop(f);
                    let _ = std::fs::remove_file(&path);
                    return Err(format!("{}: {e}", path.display()));
                }
                return Ok(noted(path, bytes.len(), from));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err(format!("{}: too many files of that name", dir.display()))
}

/// A body that was cut short is not kept as if it were whole.
fn whole(r: &Resource) -> Result<(), String> {
    let header = |n: &str| r.headers.iter().find(|h| h.0.eq_ignore_ascii_case(n)).map(|h| h.1.trim());
    let said: Option<u64> = header("content-length").and_then(|v| v.parse().ok());
    if header("content-encoding").is_none() && said.is_some_and(|n| n > r.bytes.len() as u64) {
        return Err(format!("Only {} of its {} arrived: it is larger than Swish fetches in one piece", size(r.bytes.len() as u64), size(said.unwrap_or(0))));
    }
    Ok(())
}

/// Keep what a server sent.
pub fn keep(r: &Resource) -> Result<Kept, String> {
    whole(r)?;
    save(&name_for(&r.url, &r.headers, &r.content_type), &r.bytes, &r.url)
}

/// Fetch what a link marked `download` points at, and keep it under the name the link gives.
pub fn fetch(net: &mut crate::net::Net, url: &Url, name: &str) -> Result<Kept, String> {
    let (called, r) = get(net, url, name, false)?;
    save(&called, &r.bytes, &r.url)
}

impl Kept {
    /// Stands for a file that was not kept, as its frame may keep none.
    pub fn not() -> Kept {
        Kept { name: String::new(), path: PathBuf::new(), from: String::new(), at: 0, size: 0 }
    }
}

/// Fetch something to keep, and say what to call it: by the name given, or the one its server gives it.
/// A server's word that it has no such thing is not kept, unless whatever it says is wanted (`any`).
pub fn get(net: &mut crate::net::Net, url: &Url, name: &str, any: bool) -> Result<(String, Resource), String> {
    let r = net.fetch(url)?;
    if !any && !(200..300).contains(&r.status) {
        return Err(format!("{url}: the server answered {}", r.status));
    }
    whole(&r)?;
    let mut called = if name.trim().is_empty() { name_for(&r.url, &r.headers, &r.content_type) } else { safe(name) };
    let ext = ending(&r.content_type);
    if !called.contains('.') && !ext.is_empty() {
        called = format!("{called}.{ext}");
    }
    Ok((called, r))
}

/// Put bytes where the user chose to have them, in place of what is there, and write it down.
pub fn put(path: &std::path::Path, bytes: &[u8], from: &Url) -> Result<Kept, String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(noted(path.to_path_buf(), bytes.len(), from))
}

/// May a link marked `download` on a page keep what it points at? What is the page's own, or
/// made by it; other sites say for themselves what is an attachment.
pub fn allowed(page: &Url, url: &Url) -> bool {
    matches!(url.scheme(), "blob" | "data") || url.origin() == page.origin()
}

#[cfg(not(test))]
fn file() -> Option<PathBuf> {
    Some(crate::ext::data_dir()?.join("downloads.json"))
}

fn read() -> Vec<Kept> {
    #[cfg(test)]
    let text = Some(LIST.with(|k| k.borrow().clone()));
    #[cfg(not(test))]
    let text = file().and_then(|f| std::fs::read_to_string(f).ok());
    let v: Value = text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    v.as_array().cloned().unwrap_or_default().iter().map(|e| Kept { name: text(e, "name"), path: PathBuf::from(text(e, "path")), from: text(e, "from"), at: e["at"].as_i64().unwrap_or(0), size: e["size"].as_u64().unwrap_or(0) }).collect()
}

/// Write a download down, unless the window is private.
fn note(k: &Kept) {
    let mut all = read();
    all.push(k.clone());
    let cut = all.len().saturating_sub(MOST);
    all.drain(..cut);
    let text = Value::Array(all.iter().map(|k| json!({ "name": k.name, "path": k.path.to_string_lossy(), "from": k.from, "at": k.at, "size": k.size })).collect()).to_string();
    #[cfg(test)]
    LIST.with(|l| *l.borrow_mut() = text);
    #[cfg(not(test))]
    if let Some(f) = file() {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(f, text);
    }
}

/// Take off the list what was fetched since a time (the files stay where they are). Answers how many went.
pub fn forget_since(from: i64) -> usize {
    let all = read();
    let left: Vec<&Kept> = all.iter().filter(|k| k.at < from).collect();
    let text = Value::Array(left.iter().map(|k| json!({ "name": k.name, "path": k.path.to_string_lossy(), "from": k.from, "at": k.at, "size": k.size })).collect()).to_string();
    #[cfg(test)]
    LIST.with(|l| *l.borrow_mut() = text);
    #[cfg(not(test))]
    if let Some(f) = file() {
        let _ = std::fs::write(f, text);
    }
    all.len() - left.len()
}

/// A size as people say it: 532 bytes, 1.4 MB.
pub fn size(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} bytes"),
        _ => {
            let (mut v, mut unit) = (n as f64 / 1024.0, 0);
            while v >= 1024.0 && unit < 3 {
                v /= 1024.0;
                unit += 1;
            }
            format!("{v:.1} {}", ["KB", "MB", "GB", "TB"][unit])
        }
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

const LOOK: &str = "<style>body{font-family:sans-serif;margin:0 auto;max-width:760px;padding:34px 24px;background:#f8f7f3;color:#1b1d26}\
h1{font-size:30px;margin:0 0 6px}.where{color:#7c7d84;font-size:13px;margin:0 0 22px}\
.d{display:block;padding:10px 12px;border-radius:8px;text-decoration:none;color:#1b1d26;font-size:15px}.d:hover{background:#ebe9e3}\
.d small{display:block;color:#7c7d84;font-size:12px;margin-top:3px}.gone{color:#7c7d84}.none{color:#7c7d84}</style>";

fn row(k: &Kept) -> String {
    let (date, time) = crate::places::day(k.at);
    let short: String = k.from.chars().take(90).collect();
    let small = format!("<small>{} · {date} {time} · from {}</small>", size(k.size), esc(&short));
    match Url::from_file_path(&k.path).ok().filter(|_| cfg!(test) || k.path.exists()) {
        Some(at) => format!("<a class=d href=\"{}\">{}{small}</a>", esc(at.as_str()), esc(&k.name)),
        None => format!("<div class=\"d gone\">{} (no longer there){small}</div>", esc(&k.name)),
    }
}

/// The `about:downloads` page: the latest first.
pub fn page() -> String {
    let rows: String = read().iter().rev().map(row).collect();
    let dir = folder().map(|d| format!("<p class=where>Files are kept in {}</p>", esc(&d.to_string_lossy()))).unwrap_or_default();
    let none = if crate::ext::private() { "A private window writes nothing down here; the files it fetches are still in the folder." } else { "Nothing has been fetched to keep yet." };
    format!("<!DOCTYPE html><title>Downloads</title>{LOOK}<h1>Downloads</h1>{dir}{}", if rows.is_empty() { format!("<p class=none>{none}</p>") } else { rows })
}

/// The page shown where there was none to go back to: what was kept, and where.
pub fn kept_page(k: &Kept) -> String {
    format!("<!DOCTYPE html><title>{}</title>{LOOK}<h1>Kept in Downloads</h1><p class=where>{} of {}</p>{}<p><a href=\"about:downloads\">All downloads</a></p>", esc(&k.name), size(k.size), esc(&k.from), row(k))
}

/// The page shown when a file could not be kept.
pub fn failed_page(url: &Url, why: &str) -> String {
    format!("<!DOCTYPE html><title>Not kept</title>{LOOK}<h1>This file could not be kept</h1><p>{}</p><p class=where>{}</p>", esc(url.as_str()), esc(why))
}

/// The page that shows a picture gone to by itself.
pub fn picture_page(url: &Url) -> String {
    let name = name_for(url, &[], "");
    format!("<!DOCTYPE html><title>{}</title><body style=\"margin:0;min-height:100vh;display:flex;background:#1b1d26\"><img style=\"margin:auto;max-width:100%\" src=\"{}\" alt=\"\">", esc(&name), esc(url.as_str()))
}

#[cfg(test)]
pub fn keep_in(dir: &std::path::Path) {
    FOLDER.with(|f| *f.borrow_mut() = Some(dir.to_path_buf()));
    LIST.with(|l| l.borrow_mut().clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn res(url: &str, ty: &str, headers: &[(&str, &str)], bytes: &[u8]) -> Resource {
        Resource { bytes: bytes.to_vec(), content_type: ty.into(), url: Url::parse(url).unwrap(), status: 200, headers: headers.iter().map(|h| (h.0.to_string(), h.1.to_string())).collect() }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("swish-downloads-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn what_cannot_be_shown_is_kept() {
        let wanted = |ty: &str, headers: &[(&str, &str)]| wanted(&res("https://example.test/a", ty, headers, b""));
        // Pages, text, pictures and data are shown.
        for ty in ["text/html; charset=utf-8", "text/plain", "application/xhtml+xml", "image/png", "image/svg+xml", "application/json", "text/javascript", "application/xml", ""] {
            assert!(!wanted(ty, &[]), "{ty}");
        }
        // Archives, programs, documents and film are kept.
        for ty in ["application/zip", "application/octet-stream", "video/mp4", "audio/mpeg", "application/x-msdownload", "font/woff2"] {
            assert!(wanted(ty, &[]), "{ty}");
        }
        // A PDF is shown by the viewer built in, unless its server says it is to be kept.
        assert!(!wanted("application/pdf", &[]));
        assert!(wanted("application/pdf", &[("content-disposition", "attachment; filename=a.pdf")]));
        // And whatever the server says is an attachment, even a page; "inline" says the opposite.
        assert!(wanted("text/html", &[("content-disposition", "attachment; filename=a.html")]));
        assert!(wanted("text/html", &[("Content-Disposition", " ATTACHMENT")]));
        assert!(!wanted("text/html", &[("content-disposition", "inline; filename=a.html")]));
        // Not what failed, nor what lies on the disk already.
        assert!(!super::wanted(&Resource { status: 404, ..res("https://example.test/a.zip", "application/zip", &[], b"") }));
        assert!(!super::wanted(&res("file:///C:/a.zip", "application/octet-stream", &[], b"")));
    }

    #[test]
    fn files_are_named_by_their_servers_or_their_addresses() {
        let name = |url: &str, ty: &str, cd: &str| name_for(&Url::parse(url).unwrap(), &if cd.is_empty() { vec![] } else { vec![("content-disposition".to_string(), cd.to_string())] }, ty);
        assert_eq!(name("https://example.test/files/report%20final.pdf?x=1", "application/pdf", ""), "report final.pdf");
        assert_eq!(name("https://example.test/get", "application/zip", "attachment; filename=\"my file.zip\""), "my file.zip");
        assert_eq!(name("https://example.test/get", "application/zip", "attachment; filename=plain.zip; size=3"), "plain.zip");
        assert_eq!(name("https://example.test/get", "text/plain", "attachment; filename=\"a\\\"b.txt\""), "a_b.txt");
        // The form with an encoding wins over the plain one.
        assert_eq!(name("https://example.test/get", "", "attachment; filename=\"na_ve.txt\"; filename*=UTF-8''na%C3%AFve.txt"), "naïve.txt");
        // No name: the end of the address, with an ending for its type; or the host.
        assert_eq!(name("https://example.test/download/", "application/zip", ""), "download.zip");
        assert_eq!(name("https://example.test/", "application/pdf", "attachment"), "example.test");
        assert_eq!(name("https://example.test/data", "application/x-unknown", ""), "data");
        // A name never leaves the folder or takes a name the system keeps.
        assert_eq!(name("https://example.test/x", "", "attachment; filename=\"..\\..\\evil.exe\""), "evil.exe");
        assert_eq!(name("https://example.test/x", "", "attachment; filename=\"/etc/passwd\""), "passwd");
        assert_eq!(name("https://example.test/x", "", "attachment; filename=\"con.txt\""), "_con.txt");
        assert_eq!(name("https://example.test/x", "", "attachment; filename=\".bashrc\""), "bashrc");
        assert_eq!(name("https://example.test/x", "", "attachment; filename=\"a<b>:c?.txt. \""), "a_b__c_.txt");
        assert_eq!(name("https://example.test/x", "", &format!("attachment; filename=\"{}.tar\"", "n".repeat(300))).chars().count(), 150);
    }

    #[test]
    fn a_file_never_lands_on_another() {
        let dir = temp("unique");
        keep_in(&dir);
        let from = Url::parse("https://user:secret@example.test/a.txt").unwrap();
        let first = save("a.txt", b"one", &from).unwrap();
        let second = save("a.txt", b"two!", &from).unwrap();
        let third = save("a.txt", b"", &from).unwrap();
        assert_eq!((first.name.as_str(), second.name.as_str(), third.name.as_str()), ("a.txt", "a (1).txt", "a (2).txt"));
        assert_eq!((std::fs::read(&first.path).unwrap(), std::fs::read(&second.path).unwrap()), (b"one".to_vec(), b"two!".to_vec()));
        assert_eq!(save("noext", b"x", &from).unwrap().name, "noext");
        assert_eq!(save("noext", b"x", &from).unwrap().name, "noext (1)");
        // The list has them all, the latest first on the page, without the password of the address.
        let all = read();
        assert_eq!((all.len(), all[1].size, all[0].from.as_str()), (5, 4, "https://example.test/a.txt"));
        let page = page();
        assert!(page.find("a (2).txt").unwrap() < page.find("a (1).txt").unwrap() && !page.contains("secret"), "{page}");
        assert!(page.contains("4 bytes") && page.contains("file:///"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_was_cut_short_is_not_kept() {
        let dir = temp("short");
        keep_in(&dir);
        let cut = res("https://example.test/big.bin", "application/octet-stream", &[("content-length", "10")], b"12345");
        assert!(keep(&cut).unwrap_err().contains("5 bytes of its 10 bytes"));
        assert!(!dir.join("big.bin").exists());
        // What was packed for the journey is longer than its length said.
        let packed = res("https://example.test/big.bin", "application/octet-stream", &[("content-length", "3"), ("content-encoding", "gzip")], b"12345");
        assert_eq!(keep(&packed).unwrap().name, "big.bin");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn links_marked_download_keep_what_they_point_at() {
        let dir = temp("links");
        keep_in(&dir);
        let mut net = crate::net::Net::default();
        let made = Url::parse("data:text/csv,a%2Cb%0A1%2C2").unwrap();
        let kept = fetch(&mut net, &made, "table").unwrap();
        assert_eq!((kept.name.as_str(), std::fs::read_to_string(&kept.path).unwrap().as_str()), ("table.csv", "a,b\n1,2"));
        assert_eq!(fetch(&mut net, &made, "../up/named.txt").unwrap().name, "named.txt");
        assert!(fetch(&mut net, &Url::parse("blob:https://example.test/none").unwrap(), "x").is_err());
        let page = Url::parse("https://example.test/page").unwrap();
        let may = |u: &str| allowed(&page, &Url::parse(u).unwrap());
        assert!(may("https://example.test/file.zip") && may("blob:https://example.test/1") && may("data:text/plain,x"));
        assert!(!may("https://other.test/file.zip") && !may("http://example.test/file.zip"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sizes_are_told_as_people_say_them() {
        assert_eq!((size(0), size(1023), size(1024), size(1536), size(5 * 1024 * 1024), size(3 * 1024 * 1024 * 1024)), ("0 bytes".into(), "1023 bytes".into(), "1.0 KB".into(), "1.5 KB".into(), "5.0 MB".into(), "3.0 GB".into()));
    }

    #[test]
    fn the_list_is_empty_until_something_is_kept() {
        keep_in(&temp("empty"));
        assert!(page().contains("Nothing has been fetched to keep yet"));
        assert!(picture_page(&Url::parse("https://example.test/p/cat.png").unwrap()).contains("<title>cat.png</title>"));
    }
}
