//! Browser extensions: Chrome (`.crx`, `.zip`, unpacked folder) and Firefox (`.xpi`) packages.
//!
//! Both use the WebExtensions layout: a `manifest.json` plus scripts, styles and assets. This
//! module unpacks a package, reads its manifest, keeps the installed set on disk in the profile
//! folder, and answers which content scripts and styles apply to a page.

use serde_json::Value;
use crate::map::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use url::Url;

pub struct ContentScript {
    pub matches: Vec<String>,
    pub exclude: Vec<String>,
    pub js: Vec<String>,
    pub css: Vec<String>,
    /// `run_at` is `document_start`: run before the page's own scripts.
    pub at_start: bool,
}

pub struct Extension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub manifest_version: u64,
    /// The manifest as JSON text, comments removed.
    pub manifest: String,
    /// The default locale's `messages.json`, or `{}`.
    pub messages: String,
    /// Where it was loaded from.
    pub source: PathBuf,
    pub files: HashMap<String, Vec<u8>>,
    pub scripts: Vec<ContentScript>,
}

/// What one extension adds to one page.
pub struct Injection {
    pub ext: Arc<Extension>,
    pub css: Vec<String>,
    /// Script files joined into one body, so they share top-level declarations as they would in an isolated world.
    pub js_start: String,
    pub js_end: String,
}

static LOADED: RwLock<Vec<Arc<Extension>>> = RwLock::new(Vec::new());

// ---------------------------------------------------------------- packages

fn le(b: &[u8], at: usize, n: usize) -> Option<usize> {
    let s = b.get(at..at + n)?;
    Some(s.iter().rev().fold(0usize, |acc, &x| (acc << 8) | x as usize))
}

/// The zip archive inside a package: a `.crx` file has a signature header in front of it.
fn zip_part(bytes: &[u8]) -> Result<&[u8], String> {
    if !bytes.starts_with(b"Cr24") {
        return Ok(bytes);
    }
    let skip = match le(bytes, 4, 4) {
        Some(2) => 16 + le(bytes, 8, 4).unwrap_or(0) + le(bytes, 12, 4).unwrap_or(0),
        Some(3) => 12 + le(bytes, 8, 4).unwrap_or(0),
        v => return Err(format!("unsupported crx version {v:?}")),
    };
    bytes.get(skip..).ok_or_else(|| "truncated crx header".to_string())
}

const MAX_FILE: usize = 64 * 1024 * 1024;
const MAX_TOTAL: usize = 512 * 1024 * 1024;

/// Read every file out of a zip archive (stored and deflated entries).
pub fn unzip(bytes: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    let bad = || "not a valid zip archive".to_string();
    // The end-of-central-directory record is at the end, before an optional comment.
    let from = bytes.len().saturating_sub(22 + 65535);
    let eocd = (from..bytes.len().saturating_sub(21)).rev().find(|&i| bytes[i..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?;
    let count = le(bytes, eocd + 10, 2).ok_or_else(bad)?;
    let mut at = le(bytes, eocd + 16, 4).ok_or_else(bad)?;
    let mut files = HashMap::default();
    let mut total = 0usize;
    for _ in 0..count {
        if !bytes.get(at..).is_some_and(|b| b.starts_with(b"PK\x01\x02")) {
            return Err(bad());
        }
        let method = le(bytes, at + 10, 2).ok_or_else(bad)?;
        let packed = le(bytes, at + 20, 4).ok_or_else(bad)?;
        let size = le(bytes, at + 24, 4).ok_or_else(bad)?;
        let (nlen, xlen, clen) = (le(bytes, at + 28, 2).ok_or_else(bad)?, le(bytes, at + 30, 2).ok_or_else(bad)?, le(bytes, at + 32, 2).ok_or_else(bad)?);
        let local = le(bytes, at + 42, 4).ok_or_else(bad)?;
        let name = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + nlen).ok_or_else(bad)?).replace('\\', "/");
        at += 46 + nlen + xlen + clen;
        if name.ends_with('/') {
            continue;
        }
        // A name must stay inside the package.
        if name.starts_with('/') || name.split('/').any(|p| p == "..") {
            return Err(format!("unsafe path in archive: {name}"));
        }
        if size > MAX_FILE || total + size > MAX_TOTAL {
            return Err("archive is too large".to_string());
        }
        let data_at = local + 30 + le(bytes, local + 26, 2).ok_or_else(bad)? + le(bytes, local + 28, 2).ok_or_else(bad)?;
        let raw = bytes.get(data_at..data_at + packed).ok_or_else(bad)?;
        let data = match method {
            0 => raw.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, size.max(1)).map_err(|_| format!("cannot unpack {name}"))?,
            m => return Err(format!("unsupported compression method {m} for {name}")),
        };
        total += data.len();
        files.insert(name, data);
    }
    Ok(files)
}

fn read_dir(root: &Path, dir: &Path, out: &mut HashMap<String, Vec<u8>>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            read_dir(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.insert(rel.to_string_lossy().replace('\\', "/"), bytes);
        }
    }
    Ok(())
}

/// Remove `//` and `/* */` comments, which Firefox allows in manifests.
fn strip_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if c == b'\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 1;
            } else if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
            out.push(c);
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 1;
        } else {
            out.push(c);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(|s| s.trim_start_matches('/').to_string())).collect()).unwrap_or_default()
}

/// A stable id for an extension that does not carry one: 32 letters a to p, as Chrome's ids are.
pub fn derive_id(seed: &str) -> String {
    let mut h: [u64; 2] = [0xcbf29ce484222325, 0x84222325cbf29ce4];
    for (i, b) in seed.bytes().enumerate() {
        let k = i & 1;
        h[k] = (h[k] ^ b as u64).wrapping_mul(0x100000001b3);
        h[1 - k] = h[1 - k].rotate_left(5) ^ h[k];
    }
    h.iter().flat_map(|v| (0..16).map(move |i| (b'a' + ((v >> (i * 4)) & 15) as u8) as char)).collect()
}

impl Extension {
    /// Build an extension from its unpacked files.
    pub fn from_files(files: HashMap<String, Vec<u8>>, source: &Path) -> Result<Extension, String> {
        let raw = files.get("manifest.json").ok_or("the package has no manifest.json")?;
        let text = strip_comments(String::from_utf8_lossy(raw).trim_start_matches('\u{feff}'));
        let m: Value = serde_json::from_str(&text).map_err(|e| format!("manifest.json: {e}"))?;
        let manifest_version = m.get("manifest_version").and_then(|v| v.as_u64()).ok_or("manifest.json: manifest_version is missing")?;
        if !(2..=3).contains(&manifest_version) {
            return Err(format!("manifest.json: manifest_version {manifest_version} is not supported"));
        }
        let messages = m
            .get("default_locale")
            .and_then(|l| l.as_str())
            .and_then(|l| files.get(&format!("_locales/{l}/messages.json")))
            .map(|b| strip_comments(String::from_utf8_lossy(b).trim_start_matches('\u{feff}')))
            .filter(|t| serde_json::from_str::<Value>(t).is_ok())
            .unwrap_or_else(|| "{}".to_string());
        let table: Value = serde_json::from_str(&messages).unwrap_or(Value::Null);
        // Names may be `__MSG_key__` references into the locale table.
        let text_of = |key: &str| -> String {
            let v = m.get(key).and_then(|v| v.as_str()).unwrap_or("");
            match v.strip_prefix("__MSG_").and_then(|r| r.strip_suffix("__")) {
                Some(k) => table
                    .as_object()
                    .and_then(|o| o.iter().find(|(name, _)| name.eq_ignore_ascii_case(k)))
                    .and_then(|(_, e)| e.get("message"))
                    .and_then(|s| s.as_str())
                    .unwrap_or(v)
                    .to_string(),
                None => v.to_string(),
            }
        };
        let name = text_of("name");
        if name.is_empty() {
            return Err("manifest.json: name is missing".to_string());
        }
        let gecko = |k: &str| m.get(k).and_then(|b| b.get("gecko")).and_then(|g| g.get("id")).and_then(|i| i.as_str());
        let id = match gecko("browser_specific_settings").or(gecko("applications")) {
            Some(id) => id.chars().map(|c| if c.is_ascii_alphanumeric() || "-._@".contains(c) { c } else { '_' }).collect(),
            None => derive_id(m.get("key").and_then(|k| k.as_str()).unwrap_or(&name)),
        };
        let mut scripts = Vec::new();
        for cs in m.get("content_scripts").and_then(|v| v.as_array()).into_iter().flatten() {
            scripts.push(ContentScript {
                matches: strings(cs.get("matches")),
                exclude: strings(cs.get("exclude_matches")),
                js: strings(cs.get("js")),
                css: strings(cs.get("css")),
                at_start: cs.get("run_at").and_then(|r| r.as_str()) == Some("document_start"),
            });
        }
        Ok(Extension {
            id,
            name,
            version: m.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            description: text_of("description"),
            manifest_version,
            manifest: text,
            messages,
            source: source.to_path_buf(),
            files,
            scripts,
        })
    }

    /// Load a package: a folder, or a `.crx`, `.xpi` or `.zip` file.
    pub fn load(path: &Path) -> Result<Extension, String> {
        let files = if path.is_dir() {
            let mut files = HashMap::default();
            read_dir(path, path, &mut files)?;
            files
        } else {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            unzip(zip_part(&bytes)?)?
        };
        Extension::from_files(files, path)
    }

    pub fn text(&self, file: &str) -> Option<String> {
        self.files.get(file).map(|b| String::from_utf8_lossy(b).trim_start_matches('\u{feff}').to_string())
    }
}

// ---------------------------------------------------------------- match patterns

fn glob(pat: &str, text: &str) -> bool {
    let (p, t) = (pat.as_bytes(), text.as_bytes());
    let (mut i, mut j, mut star, mut mark) = (0, 0, usize::MAX, 0);
    while j < t.len() {
        if i < p.len() && p[i] == b'*' {
            star = i;
            mark = j;
            i += 1;
        } else if i < p.len() && p[i] == t[j] {
            i += 1;
            j += 1;
        } else if star != usize::MAX {
            i = star + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == b'*')
}

/// Whether a WebExtensions match pattern (`<all_urls>`, `*://*.example.com/*`, ...) covers a URL.
pub fn pattern_matches(pattern: &str, url: &Url) -> bool {
    let scheme = url.scheme();
    let web = matches!(scheme, "http" | "https");
    if pattern == "<all_urls>" {
        return web || matches!(scheme, "file" | "ftp" | "ws" | "wss");
    }
    let Some((ps, rest)) = pattern.split_once("://") else { return false };
    if !(ps == scheme || (ps == "*" && web)) {
        return false;
    }
    let (ph, pp) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let host = url.host_str().unwrap_or("");
    let host_ok = match ph {
        "*" => true,
        _ if scheme == "file" => ph.is_empty() || ph == host,
        _ => match ph.strip_prefix("*.") {
            Some(base) => host == base || host.ends_with(&format!(".{base}")),
            None => ph.eq_ignore_ascii_case(host),
        },
    };
    let mut path = url.path().to_string();
    if let Some(q) = url.query() {
        path.push('?');
        path.push_str(q);
    }
    host_ok && glob(pp, &path)
}

// ---------------------------------------------------------------- the loaded set

/// Make an extension active for this run. A later one with the same id replaces the earlier.
pub fn add(ext: Extension) -> Arc<Extension> {
    let ext = Arc::new(ext);
    if let Ok(mut all) = LOADED.write() {
        all.retain(|e| e.id != ext.id);
        all.push(ext.clone());
    }
    ext
}

pub fn all() -> Vec<Arc<Extension>> {
    LOADED.read().map(|a| a.clone()).unwrap_or_default()
}

/// What the loaded extensions add to a page at this URL.
pub fn for_url(url: &Url) -> Vec<Injection> {
    let Ok(all) = LOADED.read() else { return Vec::new() };
    let mut out = Vec::new();
    for ext in all.iter() {
        let mut inj = Injection { ext: ext.clone(), css: Vec::new(), js_start: String::new(), js_end: String::new() };
        for cs in &ext.scripts {
            if !cs.matches.iter().any(|p| pattern_matches(p, url)) || cs.exclude.iter().any(|p| pattern_matches(p, url)) {
                continue;
            }
            inj.css.extend(cs.css.iter().filter_map(|f| ext.text(f)));
            let body = if cs.at_start { &mut inj.js_start } else { &mut inj.js_end };
            for f in &cs.js {
                if let Some(src) = ext.text(f) {
                    body.push_str(&src);
                    body.push_str("\n;\n");
                }
            }
        }
        if !(inj.css.is_empty() && inj.js_start.is_empty() && inj.js_end.is_empty()) {
            out.push(inj);
        }
    }
    out
}

/// A file addressed as `chrome-extension://<id>/<path>` or `moz-extension://<id>/<path>`.
pub fn resource(url: &Url) -> Option<Vec<u8>> {
    let id = url.host_str()?;
    let all = LOADED.read().ok()?;
    let ext = all.iter().find(|e| e.id.eq_ignore_ascii_case(id))?;
    let path = url.path().trim_start_matches('/');
    let path = url::form_urlencoded::parse(format!("p={path}").as_bytes()).next().map(|(_, v)| v.into_owned()).unwrap_or_default();
    ext.files.get(&path).cloned()
}

// ---------------------------------------------------------------- the profile folder

/// A private session: what sites store is kept in memory, and is gone when the browser closes.
pub static PRIVATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn private() -> bool {
    PRIVATE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Where what sites store is kept, unless the session is private.
pub fn data_dir() -> Option<PathBuf> {
    if private() { None } else { profile_dir() }
}

/// Where installed extensions, cookies and stored data live. `SWISH_PROFILE` overrides the default.
pub fn profile_dir() -> Option<PathBuf> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(p) = env("SWISH_PROFILE") {
        return Some(p);
    }
    DIR.get_or_init(|| {
        let (home, name) = if cfg!(windows) {
            (env("APPDATA")?, "Swish")
        } else if cfg!(target_os = "macos") {
            (env("HOME")?.join("Library/Application Support"), "Swish")
        } else {
            (env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|p| p.join(".config")))?, "swish")
        };
        let dir = home.join(name);
        // Before it had a name, the browser kept its profile in a folder called "browser".
        let old = home.join("browser");
        let ours = ["cookies.json", "storage", "extensions"].iter().any(|f| old.join(f).exists());
        if !dir.exists() && ours && std::fs::rename(&old, &dir).is_err() {
            return Some(old);
        }
        Some(dir)
    })
    .clone()
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else {
            std::fs::copy(entry.path(), dest)?;
        }
    }
    Ok(())
}

/// Copy a package into the profile so it loads on every start. Returns the installed extension.
pub fn install(path: &Path) -> Result<Extension, String> {
    let ext = Extension::load(path)?;
    let dir = profile_dir().ok_or("no profile folder")?.join("extensions");
    let dest = dir.join(&ext.id);
    let _ = remove(&ext.id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if path.is_dir() {
        copy_dir(path, &dest).map_err(|e| e.to_string())?;
    } else {
        std::fs::copy(path, &dest).map_err(|e| e.to_string())?;
    }
    Extension::load(&dest)
}

/// Remove an installed extension and its stored data. Returns whether it was installed.
pub fn remove(id: &str) -> Result<bool, String> {
    let Some(profile) = profile_dir() else { return Ok(false) };
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err("not an extension id".to_string());
    }
    let dest = profile.join("extensions").join(id);
    let found = dest.exists();
    if dest.is_dir() {
        std::fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
    } else if found {
        std::fs::remove_file(&dest).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(profile.join("extension-data").join(format!("{id}.json")));
    Ok(found)
}

/// Load every installed extension. Does nothing, and creates nothing, when none is installed.
pub fn load_installed() {
    let Some(dir) = profile_dir().map(|p| p.join("extensions")) else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        match Extension::load(&p) {
            Ok(e) => {
                add(e);
            }
            Err(e) => eprintln!("extension {}: {e}", p.display()),
        }
    }
}

fn data_file(id: &str) -> Option<PathBuf> {
    let known = LOADED.read().ok()?.iter().any(|e| e.id == id);
    known.then(|| data_dir()).flatten().map(|p| p.join("extension-data").join(format!("{id}.json")))
}

/// What extensions stored in a private session: kept for as long as it runs, and never written down.
static UNWRITTEN: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// The JSON text an extension saved with `storage.local`, or `{}`.
pub fn stored(id: &str) -> String {
    if private() {
        let kept = UNWRITTEN.lock().ok().and_then(|all| all.iter().find(|e| e.0 == id).map(|e| e.1.clone()));
        return kept.unwrap_or_else(|| "{}".to_string());
    }
    data_file(id).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_else(|| "{}".to_string())
}

pub fn store(id: &str, json: &str) {
    if private() {
        if let Ok(mut all) = UNWRITTEN.lock() {
            all.retain(|e| e.0 != id);
            all.push((id.to_string(), json.to_string()));
        }
        return;
    }
    if let Some(f) = data_file(id) {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(f, json);
    }
}

/// The `about:extensions` page.
pub fn about_page() -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;");
    let mut rows = String::new();
    for e in all() {
        rows.push_str(&format!(
            "<div class=e><h2>{} <small>{}</small></h2><p>{}</p><p class=m>Manifest V{} &middot; {} content script group(s) &middot; id <code>{}</code><br>{}</p></div>",
            esc(&e.name),
            esc(&e.version),
            esc(&e.description),
            e.manifest_version,
            e.scripts.len(),
            esc(&e.id),
            esc(&e.source.display().to_string())
        ));
    }
    if rows.is_empty() {
        rows = "<p>No extensions are loaded.</p>".to_string();
    }
    format!(
        "<!DOCTYPE html><title>Extensions</title><style>body{{font-family:sans-serif;margin:40px;color:#1f2430}}h1{{font-size:26px}}h2{{font-size:17px;margin:0 0 6px}}small{{color:#6b7280;font-weight:normal}}.e{{border:1px solid #d9dde5;padding:14px 18px;margin:12px 0;background:#f7f8fb}}p{{margin:4px 0}}.m{{color:#6b7280;font-size:13px}}pre{{background:#f0f2f6;padding:10px}}</style>\
<h1>Extensions</h1>{rows}<h2 style='margin-top:28px'>Add or remove</h2><p>Chrome packages (.crx, .zip or an unpacked folder) and Firefox packages (.xpi) are accepted.</p>\
<pre>browser --install-extension=PATH\nbrowser --remove-extension=ID\nbrowser --load-extension=PATH   (this run only)</pre>"
    )
}
