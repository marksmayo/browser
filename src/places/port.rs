//! Bookmarks from and for other browsers.
//!
//! Every browser reads and writes the old Netscape file of bookmarks (an HTML file of nested
//! `<DL>` lists), so that is what is written, and read. Bookmarks are also read straight from
//! the browsers installed here where that is only reading a file: the `Bookmarks` file (JSON) of
//! Chrome, Edge, Opera, Brave and Vivaldi, the newest of Firefox's backups
//! (`bookmarkbackups/*.jsonlz4`: JSON, packed with LZ4) or what it has now (`places.sqlite`, see
//! `others`), and Safari's `Bookmarks.plist` (see `plist`). Where each has its history is said here too.
//!
//! Bookmarks that are scripts come in as well, and are shown for what they are (`store::is_script`).

use super::store::{tags_of, Node, Tree, BAR, OTHER};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Bookmarks read from somewhere else: those of its bar, and the rest.
#[derive(Debug, Default, PartialEq)]
pub struct Read {
    pub bar: Vec<Node>,
    pub other: Vec<Node>,
    /// The pictures of sites that came with them: the address of a page, and its picture as a `data:` address.
    pub icons: Vec<(String, String)>,
}

impl Read {
    /// How many bookmarks there are (folders are not counted).
    pub fn count(&self) -> usize {
        fn count(n: &Node) -> usize {
            n.is_mark() as usize + n.kids.iter().map(count).sum::<usize>()
        }
        self.bar.iter().chain(&self.other).map(count).sum()
    }

    /// How many of them are scripts.
    pub fn scripts(&self) -> usize {
        fn count(n: &Node) -> usize {
            n.is_script() as usize + n.kids.iter().map(count).sum::<usize>()
        }
        self.bar.iter().chain(&self.other).map(count).sum()
    }
}

fn folder(title: &str, added: i64, kids: Vec<Node>) -> Node {
    Node { title: title.to_string(), added, kids, ..Node::default() }
}

fn mark(title: String, url: &str, added: i64) -> Node {
    Node { title, url: Some(url.to_string()), added, ..Node::default() }
}

// ---------------------------------------------------------------- the Netscape file

/// The beginning of a text: no more than `n` bytes of it, and no letter cut in two.
fn head(s: &str, n: usize) -> &str {
    let mut end = s.len().min(n);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

pub(super) fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = head(rest, 12).find(';');
        let known = end.and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, e + 1))
        });
        match known {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The value of an attribute in the inside of a tag: `HREF="..."`.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let name = name.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(&name) {
        let (start, end) = (from + i, from + i + name.len());
        from = end;
        if start == 0 || !lower.as_bytes()[start - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = tag[end..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let value = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
            _ => rest.split(|c: char| c.is_ascii_whitespace()).next().unwrap_or(""),
        };
        return Some(unescape(value));
    }
    None
}

/// Read a Netscape file of bookmarks. `None` if it is not one.
pub fn from_html(text: &str) -> Option<Read> {
    let top = head(text, 2048).to_ascii_lowercase();
    if !top.contains("netscape-bookmark-file") && !top.contains("<dl>") {
        return None;
    }
    let mut read = Read::default();
    // The folders that are open: each with what it has so far, and whether it is the bar's.
    let mut open: Vec<(Node, bool)> = vec![(folder("", 0, Vec::new()), false)];
    // A folder named by <H3> that its <DL> has yet to open.
    let mut named: Option<(Node, bool)> = None;
    let mut rest = text;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        if rest.starts_with("!--") {
            rest = rest.find("-->").map_or("", |e| &rest[e + 3..]);
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let (tag, after) = (&rest[..gt], &rest[gt + 1..]);
        rest = after;
        let name = tag.split(|c: char| c.is_ascii_whitespace()).next().unwrap_or("").to_ascii_lowercase();
        // The text up to the tag that closes this one.
        let text_to = |close: &str| {
            let lower = head(after, 4096).to_ascii_lowercase();
            let end = lower.find(close).unwrap_or(lower.find('<').unwrap_or(lower.len()));
            (unescape(after[..end].trim()), end)
        };
        let date = |a: &str| attr(tag, a).and_then(|d| d.trim().parse::<i64>().ok()).unwrap_or(0);
        match name.as_str() {
            "h3" => {
                let (title, end) = text_to("</h3>");
                rest = &after[end..];
                // Safari has no list around the whole, and knows its bar only by name.
                let favourites = open.len() == 1 && matches!(title.as_str(), "Favorites" | "Favourites" | "BookmarksBar" | "Bookmarks Bar");
                let bar = favourites || attr(tag, "personal_toolbar_folder").is_some_and(|v| v.eq_ignore_ascii_case("true"));
                // A folder that never got its list is a folder all the same.
                if let Some((empty, _)) = named.take() {
                    open.last_mut()?.0.kids.push(empty);
                }
                named = Some((folder(&title, date("add_date"), Vec::new()), bar));
            }
            "dl" => open.push(named.take().unwrap_or_else(|| (folder("", 0, Vec::new()), false))),
            "/dl" => {
                if let Some((empty, _)) = named.take() {
                    open.last_mut()?.0.kids.push(empty);
                }
                if open.len() > 1 {
                    let (done, bar) = open.pop()?;
                    if bar {
                        read.bar.extend(done.kids);
                    } else if open.len() == 1 && done.title.is_empty() {
                        // The list that holds everything.
                        open[0].0.kids.extend(done.kids);
                    } else {
                        open.last_mut()?.0.kids.push(done);
                    }
                }
            }
            "a" => {
                let (title, end) = text_to("</a>");
                rest = &after[end..];
                if let Some(url) = attr(tag, "href").filter(|u| !u.is_empty() && !u.starts_with("place:") && super::store::may_mark(u)) {
                    if let Some(icon) = attr(tag, "icon").filter(|i| i.starts_with("data:image/")) {
                        read.icons.push((url.clone(), icon));
                    }
                    let mut mark = mark(title, &url, date("add_date"));
                    mark.tags = attr(tag, "tags").map(|t| tags_of(&t)).unwrap_or_default();
                    // A keyword for a form that is sent, not gone to, would be of no use here.
                    mark.keyword = attr(tag, "shortcuturl").filter(|_| attr(tag, "post_data").is_none()).unwrap_or_default().to_lowercase();
                    // One before any list at all is still a bookmark.
                    open.last_mut()?.0.kids.push(mark);
                }
            }
            "hr" => {
                // A folder that never got its list comes before it.
                if let Some((empty, _)) = named.take() {
                    open.last_mut()?.0.kids.push(empty);
                }
                open.last_mut()?.0.kids.push(Node::rule(date("add_date")));
            }
            _ => {}
        }
    }
    // Lists that were never closed.
    while open.len() > 1 {
        let (done, bar) = open.pop()?;
        if bar {
            read.bar.extend(done.kids);
        } else if done.title.is_empty() {
            open.last_mut()?.0.kids.extend(done.kids);
        } else {
            open.last_mut()?.0.kids.push(done);
        }
    }
    read.other = open.pop()?.0.kids;
    Some(read)
}

/// Write the bookmarks as a Netscape file, which every browser reads. `icon` gives the picture
/// of a page's site as a `data:` address, if there is one.
pub fn to_html(tree: &Tree, icon: &dyn Fn(&str) -> Option<String>) -> String {
    fn list(kids: &[Node], depth: usize, icon: &dyn Fn(&str) -> Option<String>, out: &mut String) {
        let pad = "    ".repeat(depth);
        for k in kids {
            match &k.url {
                None if k.rule => out.push_str(&format!("{pad}<HR>\n")),
                Some(url) => {
                    let pic = icon(url).map(|i| format!(" ICON=\"{}\"", escape(&i))).unwrap_or_default();
                    let word = if k.keyword.is_empty() { String::new() } else { format!(" SHORTCUTURL=\"{}\"", escape(&k.keyword)) };
                    let tags = if k.tags.is_empty() { String::new() } else { format!(" TAGS=\"{}\"", escape(&k.tags.join(","))) };
                    out.push_str(&format!("{pad}<DT><A HREF=\"{}\" ADD_DATE=\"{}\"{pic}{word}{tags}>{}</A>\n", escape(url), k.added, escape(&k.title)));
                }
                None => {
                    out.push_str(&format!("{pad}<DT><H3 ADD_DATE=\"{}\">{}</H3>\n{pad}<DL><p>\n", k.added, escape(&k.title)));
                    list(&k.kids, depth + 1, icon, out);
                    out.push_str(&format!("{pad}</DL><p>\n"));
                }
            }
        }
    }
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<!-- This is an automatically generated file.\n     It will be read and overwritten.\n     DO NOT EDIT! -->\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    let bar = &tree.roots[0];
    out.push_str(&format!("    <DT><H3 ADD_DATE=\"{}\" PERSONAL_TOOLBAR_FOLDER=\"true\">{}</H3>\n    <DL><p>\n", bar.added, escape(&bar.title)));
    list(&bar.kids, 2, icon, &mut out);
    out.push_str("    </DL><p>\n");
    list(&tree.roots[1].kids, 1, icon, &mut out);
    out.push_str("</DL><p>\n");
    out
}

// ---------------------------------------------------------------- Chrome and its kin

/// Read the `Bookmarks` file of Chrome, Edge, Opera, Brave or Vivaldi.
pub fn from_chrome(json: &str) -> Option<Read> {
    fn node(v: &Value) -> Option<Node> {
        // Times are in millionths of a second since 1601.
        let added = v["date_added"].as_str().and_then(|d| d.parse::<i64>().ok()).map_or(0, |d| (d / 1_000_000 - 11_644_473_600).max(0));
        let title = v["name"].as_str().unwrap_or("").to_string();
        match v["type"].as_str()? {
            "url" => {
                let url = v["url"].as_str().filter(|u| super::store::may_mark(u))?;
                Some(mark(title, url, added))
            }
            "folder" => Some(folder(&title, added, v["children"].as_array()?.iter().filter_map(node).collect())),
            _ => None,
        }
    }
    let v: Value = serde_json::from_str(json).ok()?;
    let roots = v["roots"].as_object()?;
    let mut read = Read::default();
    for (key, root) in roots {
        // Opera keeps more roots under one of them.
        let inner: Vec<(&String, &Value)> = match root["children"].as_array() {
            Some(_) => vec![(key, root)],
            None => root.as_object().map(|o| o.iter().collect()).unwrap_or_default(),
        };
        for (key, root) in inner {
            if key == "trash" {
                continue;
            }
            let Some(n) = node(root) else { continue };
            match key.as_str() {
                "bookmark_bar" => read.bar.extend(n.kids),
                "other" | "unsorted" | "userRoot" => read.other.extend(n.kids),
                _ if n.kids.is_empty() => {}
                _ => read.other.push(n),
            }
        }
    }
    Some(read)
}

// ---------------------------------------------------------------- Firefox

/// Unpack an LZ4 block. `size` is how long what it holds is said to be.
pub fn unlz4(block: &[u8], size: usize) -> Option<Vec<u8>> {
    // What it says of its length is not taken on trust for more than this.
    let mut out = Vec::with_capacity(size.min(64 << 20));
    let mut i = 0;
    let more = |i: &mut usize, mut n: usize| -> Option<usize> {
        if n == 15 {
            loop {
                let b = *block.get(*i)?;
                *i += 1;
                n += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        Some(n)
    };
    while i < block.len() {
        let token = block[i];
        i += 1;
        let lit = more(&mut i, (token >> 4) as usize)?;
        out.extend_from_slice(block.get(i..i + lit)?);
        i += lit;
        if i >= block.len() {
            break;
        }
        let offset = u16::from_le_bytes([*block.get(i)?, *block.get(i + 1)?]) as usize;
        i += 2;
        let len = more(&mut i, (token & 15) as usize)? + 4;
        if offset == 0 || offset > out.len() || out.len() + len > (256 << 20) {
            return None;
        }
        // What is copied may run into what it writes: byte by byte.
        let from = out.len() - offset;
        for k in 0..len {
            out.push(out[from + k]);
        }
    }
    Some(out)
}

/// Read one of Firefox's backups of its bookmarks: `mozLz40`, a length, and an LZ4 block of JSON.
pub fn from_firefox(bytes: &[u8]) -> Option<Read> {
    let block = bytes.strip_prefix(b"mozLz40\0")?;
    let size = u32::from_le_bytes(block.get(..4)?.try_into().ok()?) as usize;
    from_firefox_json(&String::from_utf8_lossy(&unlz4(&block[4..], size)?))
}

/// The JSON inside such a backup (which Firefox also writes plainly, as `bookmarks-<date>.json`).
pub fn from_firefox_json(json: &str) -> Option<Read> {
    fn node(v: &Value) -> Option<Node> {
        // Times are in millionths of a second since 1970.
        let added = v["dateAdded"].as_i64().map_or(0, |d| d / 1_000_000);
        let title = v["title"].as_str().unwrap_or("").to_string();
        match v["type"].as_str()? {
            "text/x-moz-place" => {
                let url = v["uri"].as_str().filter(|u| !u.starts_with("place:") && super::store::may_mark(u))?;
                let keyword = v["keyword"].as_str().filter(|_| !v["postData"].is_string()).unwrap_or("").to_lowercase();
                Some(Node { tags: tags_of(v["tags"].as_str().unwrap_or("")), keyword, ..mark(title, url, added) })
            }
            "text/x-moz-place-separator" => Some(Node::rule(added)),
            "text/x-moz-place-container" => Some(folder(&title, added, v["children"].as_array().map(|c| c.iter().filter_map(node).collect()).unwrap_or_default())),
            _ => None,
        }
    }
    let v: Value = serde_json::from_str(json).ok()?;
    if v["type"].as_str() != Some("text/x-moz-place-container") {
        return None;
    }
    let mut read = Read::default();
    for root in v["children"].as_array()? {
        let Some(n) = node(root) else { continue };
        match root["root"].as_str().unwrap_or("") {
            "toolbarFolder" => read.bar.extend(n.kids),
            "bookmarksMenuFolder" | "unfiledBookmarksFolder" => read.other.extend(n.kids),
            _ if n.kids.is_empty() => {}
            _ => read.other.push(n),
        }
    }
    Some(read)
}

// ---------------------------------------------------------------- Safari

/// Read Safari's `Bookmarks.plist`, as `plist` makes it out.
pub fn from_safari(v: &Value) -> Option<Read> {
    fn node(v: &Value) -> Option<Node> {
        match v["WebBookmarkType"].as_str()? {
            "WebBookmarkTypeLeaf" => {
                let url = v["URLString"].as_str().filter(|u| super::store::may_mark(u))?;
                let title = v["URIDictionary"]["title"].as_str().or(v["Title"].as_str()).unwrap_or("");
                Some(mark(title.to_string(), url, v["ReadingList"]["DateAdded"].as_i64().unwrap_or(0)))
            }
            "WebBookmarkTypeList" => Some(folder(v["Title"].as_str().unwrap_or(""), 0, v["Children"].as_array().map(|c| c.iter().filter_map(node).collect()).unwrap_or_default())),
            // What stands for the history and the like.
            _ => None,
        }
    }
    let mut read = Read::default();
    for kid in v["Children"].as_array()? {
        let Some(mut n) = node(kid) else { continue };
        match n.title.as_str() {
            "BookmarksBar" => read.bar.extend(n.kids),
            "BookmarksMenu" => read.other.extend(n.kids),
            "com.apple.ReadingList" if n.kids.is_empty() => {}
            "com.apple.ReadingList" => {
                n.title = "Reading list".to_string();
                read.other.push(n);
            }
            _ => read.other.push(n),
        }
    }
    Some(read)
}

// ---------------------------------------------------------------- finding and bringing in

/// A file longer than this is not one of bookmarks.
const MOST: u64 = 64 << 20;

/// Read bookmarks from a file, whichever of the kinds it is.
pub fn read_file(path: &Path) -> Result<Read, String> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sqlite")) {
        // Where Firefox lets nobody near what it has now, there is what it had last.
        return super::others::firefox_marks(path).or_else(|e| latest(path.parent().unwrap_or(path)).ok_or(e).and_then(|f| read_file(&f.1)));
    }
    let bytes = std::fs::metadata(path).and_then(|m| if m.len() > MOST { Err(std::io::Error::other("too large to be a file of bookmarks")) } else { std::fs::read(path) }).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied if path.ends_with("Safari/Bookmarks.plist") => {
            "macOS keeps Safari's bookmarks from other programs: give Swish Full Disk Access in System Settings, or use Export in Safari's File menu and import that file".to_string()
        }
        _ => format!("{}: {e}", path.display()),
    })?;
    let read = if bytes.starts_with(b"mozLz40\0") {
        from_firefox(&bytes)
    } else if bytes.starts_with(b"bplist00") || head(&String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]), 1024).contains("<plist") {
        super::plist::read(&bytes).as_ref().and_then(from_safari)
    } else {
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_start_matches('\u{feff}');
        if text.trim_start().starts_with('{') { from_chrome(text).or_else(|| from_firefox_json(text)) } else { from_html(text) }
    };
    read.ok_or_else(|| format!("{}: not a file of bookmarks that Swish can read", path.display()))
}

/// A browser found on this machine, and where its bookmarks are.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub name: &'static str,
    pub path: PathBuf,
}

/// What of a browser is looked for.
#[derive(Clone, Copy, PartialEq)]
pub enum Kept {
    Bookmarks,
    History,
}

/// The newest of the backups of bookmarks in a profile of Firefox, and when it was written.
fn latest(profile: &Path) -> Option<(std::time::SystemTime, PathBuf)> {
    let files = std::fs::read_dir(profile.join("bookmarkbackups")).ok()?.flatten().filter(|f| {
        let name = f.file_name().to_string_lossy().to_ascii_lowercase();
        name.ends_with(".jsonlz4") || name.ends_with(".json")
    });
    files.filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).max()
}

/// The browsers whose bookmarks or history can be read here, looked for where each keeps its profile:
/// under the folders for programs' own data (`local` and `roaming` on Windows) or the user's own (`home`).
pub fn installed_in(what: Kept, local: Option<&Path>, roaming: Option<&Path>, home: Option<&Path>) -> Vec<Found> {
    let mut out = Vec::new();
    let (kin_file, safari_file) = if what == Kept::Bookmarks { ("Bookmarks", "Bookmarks.plist") } else { ("History", "History.db") };
    let at = |base: Option<&Path>, rel: &str| base.map(|b| rel.split('/').fold(b.to_path_buf(), |p, part| p.join(part)));
    // Chrome and its kin: a file in the profile, which is `Default` unless the user made others.
    let kin: [(&'static str, [Option<PathBuf>; 3]); 6] = [
        ("Chrome", [at(local, "Google/Chrome/User Data"), at(home, "Library/Application Support/Google/Chrome"), at(home, ".config/google-chrome")]),
        ("Edge", [at(local, "Microsoft/Edge/User Data"), at(home, "Library/Application Support/Microsoft Edge"), at(home, ".config/microsoft-edge")]),
        ("Opera", [at(roaming, "Opera Software/Opera Stable"), at(home, "Library/Application Support/com.operasoftware.Opera"), at(home, ".config/opera")]),
        ("Brave", [at(local, "BraveSoftware/Brave-Browser/User Data"), at(home, "Library/Application Support/BraveSoftware/Brave-Browser"), at(home, ".config/BraveSoftware/Brave-Browser")]),
        ("Vivaldi", [at(local, "Vivaldi/User Data"), at(home, "Library/Application Support/Vivaldi"), at(home, ".config/vivaldi")]),
        ("Chromium", [at(local, "Chromium/User Data"), at(home, "Library/Application Support/Chromium"), at(home, ".config/chromium")]),
    ];
    for (name, dirs) in kin {
        let file = dirs.into_iter().flatten().flat_map(|d| [d.join("Default").join(kin_file), d.join(kin_file), d.join("Profile 1").join(kin_file)]).find(|f| f.is_file());
        if let Some(path) = file {
            out.push(Found { name, path });
        }
    }
    // Firefox: what was last written in any of its profiles, or else the newest backup there.
    let profiles = [at(roaming, "Mozilla/Firefox/Profiles"), at(home, "Library/Application Support/Firefox/Profiles"), at(home, ".mozilla/firefox")];
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for dir in profiles.into_iter().flatten() {
        for profile in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let now = profile.path().join("places.sqlite");
            // What was changed last may be only in the log beside it.
            let when = |p: &Path| std::fs::metadata(p).ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok());
            let own = when(&now).map(|t| (t.max(when(&now.with_extension("sqlite-wal")).unwrap_or(t)), now));
            let found = own.or_else(|| latest(&profile.path()).filter(|_| what == Kept::Bookmarks));
            newest = newest.into_iter().chain(found).max();
        }
    }
    if let Some((_, path)) = newest {
        out.push(Found { name: "Firefox", path });
    }
    // Safari's file may be there without our being let near it: what to do is said when it is asked for.
    if let Some(path) = at(home, &format!("Library/Safari/{safari_file}")) {
        if std::fs::metadata(&path).map_or_else(|e| e.kind() == std::io::ErrorKind::PermissionDenied, |m| m.is_file()) {
            out.push(Found { name: "Safari", path });
        }
    }
    out
}

/// The browsers on this machine whose bookmarks or history can be read.
pub fn installed(what: Kept) -> Vec<Found> {
    // Tests never look at the machine's own browsers.
    #[cfg(test)]
    return {
        let _ = what;
        Vec::new()
    };
    #[cfg(not(test))]
    {
        let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let (local, roaming) = if cfg!(windows) { (env("LOCALAPPDATA"), env("APPDATA")) } else { (None, None) };
        let home = if cfg!(windows) { None } else { env("HOME") };
        installed_in(what, local.as_deref(), roaming.as_deref(), home.as_deref())
    }
}

/// Put what was read among the bookmarks: where there are none yet, as it was (the bar's on the
/// bar); otherwise in a folder of its own, so that nothing of the user's is mixed up with it.
/// Answers how many bookmarks came in.
pub fn bring_in(tree: &mut Tree, read: Read, from: &str, now: i64) -> usize {
    let n = read.count();
    if n == 0 {
        return 0;
    }
    if tree.count() == 0 && tree.roots.iter().all(|r| r.kids.is_empty()) {
        for k in read.bar {
            tree.graft(BAR, None, k);
        }
        for k in read.other {
            tree.graft(OTHER, None, k);
        }
        return n;
    }
    let mut kids = read.other;
    if !read.bar.is_empty() {
        kids.insert(0, folder("Bookmarks bar", now, read.bar));
    }
    tree.graft(OTHER, None, folder(&format!("Imported from {from}"), now, kids));
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file as Chrome writes it when asked to export.
    const EXPORTED: &str = "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<!-- This is an automatically generated file.\n     It will be read and overwritten.\n     DO NOT EDIT! -->\n\
        <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n\
        \x20   <DT><H3 ADD_DATE=\"1700000000\" LAST_MODIFIED=\"1700000500\" PERSONAL_TOOLBAR_FOLDER=\"true\">Bookmarks bar</H3>\n    <DL><p>\n\
        \x20       <DT><A HREF=\"https://example.com/?a=1&amp;b=2\" ADD_DATE=\"1700000001\" ICON=\"data:image/png;base64,AAAA\">Example &amp; &lt;more&gt;</A>\n\
        \x20       <DT><H3 ADD_DATE=\"1700000002\" LAST_MODIFIED=\"0\">Work</H3>\n        <DL><p>\n\
        \x20           <DT><A HREF=\"https://work.example/tracker\" ADD_DATE=\"1700000003\">Tracker</A>\n\
        \x20           <DT><H3 ADD_DATE=\"1700000004\">Empty</H3>\n            <DL><p>\n            </DL><p>\n\
        \x20       </DL><p>\n\
        \x20       <DT><A HREF=\"javascript:alert(1)\" ADD_DATE=\"1\">A bookmarklet</A>\n\
        \x20   </DL><p>\n\
        \x20   <DT><A HREF=\"https://other.example/\" ADD_DATE=\"1700000005\">Caf&#233; &#x263A;</A>\n\
        \x20   <DT><H3 ADD_DATE=\"1700000006\">Reading</H3>\n    <DL><p>\n\
        \x20       <DT><A HREF=\"https://read.example/a\">No date</A>\n        <DD>A note about it\n        <HR>\n\
        \x20   </DL><p>\n</DL><p>\n";

    fn names(kids: &[Node]) -> Vec<String> {
        kids.iter().map(|k| if k.rule { "---".to_string() } else if k.is_folder() { format!("[{}: {}]", k.title, names(&k.kids).join(", ")) } else { k.title.clone() }).collect()
    }

    #[test]
    fn the_file_every_browser_writes_is_read() {
        let read = from_html(EXPORTED).unwrap();
        assert_eq!(names(&read.bar), ["Example & <more>", "[Work: Tracker, [Empty: ]]", "A bookmarklet"]);
        assert_eq!(names(&read.other), ["Café ☺", "[Reading: No date, ---]"]);
        assert_eq!((read.count(), read.scripts(), read.bar[2].is_script()), (5, 1, true));
        assert_eq!((read.bar[0].url.as_deref(), read.bar[0].added), (Some("https://example.com/?a=1&b=2"), 1700000001));
        assert_eq!((read.bar[1].added, read.other[1].kids[0].added), (1700000002, 0));
        assert_eq!(read.icons, [("https://example.com/?a=1&b=2".to_string(), "data:image/png;base64,AAAA".to_string())]);
        // As Firefox writes it: small differences in the tags, and its own names for the folders.
        let firefox = "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<meta http-equiv=\"Content-Type\" content=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks Menu</H1>\n\n<DL><p>\n\
            <DT><A HREF=\"https://menu.example/\" ADD_DATE=\"1700000000\" LAST_MODIFIED=\"1700000000\">In the menu</A>\n\
            <DT><H3 ADD_DATE=\"1700000000\" PERSONAL_TOOLBAR_FOLDER=\"true\">Bookmarks Toolbar</H3>\n<DL><p>\n<DT><A HREF=\"https://bar.example/\">On the bar</A>\n<DT><A HREF=\"place:sort=8\">Most Visited</A>\n</DL><p>\n\
            <DT><H3 UNFILED_BOOKMARKS_FOLDER=\"true\">Other Bookmarks</H3>\n<DL><p>\n<DT><A HREF='https://unfiled.example/'>Unfiled</A>\n</DL><p>\n</DL>";
        let read = from_html(firefox).unwrap();
        assert_eq!((names(&read.bar), names(&read.other)), (vec!["On the bar".to_string()], vec!["In the menu".to_string(), "[Other Bookmarks: Unfiled]".to_string()]));
        // What is cut short gives what it had; what is no such file gives nothing.
        let cut = &EXPORTED[..EXPORTED.find("Tracker").unwrap() + 12];
        assert_eq!(names(&from_html(cut).unwrap().bar), ["Example & <more>", "[Work: Tracker]"]);
        assert_eq!(from_html("<html><body><p>Just a page</p>"), None);
        assert_eq!(unescape("a &amp;&lt; b &bogus; &#65;&#x42; & c &"), "a &< b &bogus; AB & c &");
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let mut tree = Tree::default();
        let read = from_html(EXPORTED).unwrap();
        assert_eq!(bring_in(&mut tree, read, "a file", 1700009999), 5);
        assert_eq!(names(&tree.roots[0].kids), ["Example & <more>", "[Work: Tracker, [Empty: ]]", "A bookmarklet"]);
        let first = tree.roots[0].kids[0].id;
        assert!(tree.tag(first, "a \"b\",<c> & d") && tree.set_keyword(first, "ex"));
        let html = to_html(&tree, &|url| url.contains("example.com").then(|| "data:image/png;base64,QUJD".to_string()));
        assert!(html.starts_with("<!DOCTYPE NETSCAPE-Bookmark-file-1>") && html.contains("PERSONAL_TOOLBAR_FOLDER=\"true\""));
        assert!(html.contains("<DT><A HREF=\"https://example.com/?a=1&amp;b=2\" ADD_DATE=\"1700000001\" ICON=\"data:image/png;base64,QUJD\" SHORTCUTURL=\"ex\" TAGS=\"a &quot;b&quot;,&lt;c&gt; &amp; d\">Example &amp; &lt;more&gt;</A>"), "{html}");
        let back = from_html(&html).unwrap();
        assert_eq!((names(&back.bar), names(&back.other)), (names(&tree.roots[0].kids), names(&tree.roots[1].kids)));
        assert_eq!((back.count(), back.bar[0].tags.join("|"), back.bar[0].keyword.as_str()), (5, "a \"b\"|<c> & d".to_string(), "ex"));
        assert_eq!(back.bar[2].url.as_deref(), Some("javascript:alert(1)"));
        // Brought in a second time, it goes in a folder of its own, and every bookmark has a number of its own.
        assert_eq!(bring_in(&mut tree, back, "Chrome", 1700010000), 5);
        assert_eq!(names(&tree.roots[1].kids)[2], "[Imported from Chrome: [Bookmarks bar: Example & <more>, [Work: Tracker, [Empty: ]], A bookmarklet], Café ☺, [Reading: No date, ---]]");
        let mut ids = Vec::new();
        tree.walk(|n, _, _| ids.push(n.id));
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!((ids.len(), tree.count()), (n, 10));
        assert_eq!(Tree::from_json(&tree.to_json()), Some(tree));
        assert_eq!(bring_in(&mut Tree::default(), Read::default(), "nowhere", 0), 0);
    }

    #[test]
    fn separators_go_out_and_come_in() {
        let mut tree = Tree::default();
        tree.add(BAR, None, "One", Some("https://one.example/"), 1);
        tree.divide(BAR, None, 1);
        let f = tree.add(BAR, None, "Folder", None, 1).unwrap();
        tree.divide(f, None, 1);
        let line = tree.divide(OTHER, Some(0), 1).unwrap();
        assert_eq!((tree.count(), tree.find(line).unwrap().is_folder(), tree.add(line, None, "In it", None, 1)), (1, false, None));
        assert!(!tree.edit(line, Some("Named"), None) && !tree.tag(line, "x") && !tree.set_keyword(line, "x") && !tree.move_to(f, line, 0));
        let html = to_html(&tree, &|_| None);
        assert_eq!(html.matches("<HR>").count(), 3);
        let back = from_html(&html).unwrap();
        assert_eq!((names(&back.bar), names(&back.other)), (vec!["One".to_string(), "---".to_string(), "[Folder: ---]".to_string()], vec!["---".to_string()]));
        assert_eq!(Tree::from_json(&tree.to_json()), Some(tree));
    }

    const CHROME: &str = r#"{"checksum":"0","roots":{"bookmark_bar":{"children":[
        {"date_added":"13350000000000000","guid":"a","id":"5","name":"Example","type":"url","url":"https://example.com/"},
        {"children":[{"date_added":"13350000001000000","id":"7","name":"Deep","type":"url","url":"https://deep.example/x"},
                     {"id":"8","name":"Script","type":"url","url":"javascript:void(0)"}],
         "date_added":"13350000000000000","id":"6","name":"Folder","type":"folder"}],
        "id":"1","name":"Bookmarks bar","type":"folder"},
      "other":{"children":[{"date_added":"0","id":"9","name":"Other one","type":"url","url":"https://other.example/"}],"id":"2","name":"Other bookmarks","type":"folder"},
      "synced":{"children":[],"id":"3","name":"Mobile bookmarks","type":"folder"}},"version":1}"#;

    #[test]
    fn the_bookmarks_of_chrome_and_its_kin_are_read() {
        let read = from_chrome(CHROME).unwrap();
        assert_eq!((names(&read.bar), names(&read.other)), (vec!["Example".to_string(), "[Folder: Deep, Script]".to_string()], vec!["Other one".to_string()]));
        // 13350000000000000 millionths of a second since 1601 is early in 2024.
        assert_eq!((read.bar[0].added, read.other[0].added), (13_350_000_000 - 11_644_473_600, 0));
        // Opera keeps its roots one level down, with a bin for what was thrown away.
        let opera = r#"{"roots":{"bookmark_bar":{"children":[{"name":"Bar","type":"url","url":"https://bar.example/"}],"type":"folder"},
            "custom_root":{"speedDial":{"children":[{"name":"Dial","type":"url","url":"https://dial.example/"}],"name":"Speed Dial","type":"folder"},
                           "trash":{"children":[{"name":"Thrown away","type":"url","url":"https://bin.example/"}],"name":"Trash","type":"folder"},
                           "unsorted":{"children":[{"name":"Loose","type":"url","url":"https://loose.example/"}],"name":"Unsorted","type":"folder"}}}}"#;
        let read = from_chrome(opera).unwrap();
        assert_eq!((names(&read.bar), names(&read.other)), (vec!["Bar".to_string()], vec!["[Speed Dial: Dial]".to_string(), "Loose".to_string()]));
        assert_eq!((from_chrome("{\"roots\": 5}"), from_chrome("not json")), (None, None));
    }

    /// Pack bytes as an LZ4 block the simple way: as they are, with one stretch copied from before.
    fn lz4(parts: (&[u8], usize, usize, &[u8])) -> Vec<u8> {
        let (lit, offset, len, tail) = parts;
        let mut out = Vec::new();
        let long = |out: &mut Vec<u8>, mut n: usize| {
            while n >= 255 {
                out.push(255);
                n -= 255;
            }
            out.push(n as u8);
        };
        out.push(((lit.len().min(15) as u8) << 4) | (len - 4).min(15) as u8);
        if lit.len() >= 15 {
            long(&mut out, lit.len() - 15);
        }
        out.extend_from_slice(lit);
        out.extend_from_slice(&(offset as u16).to_le_bytes());
        if len - 4 >= 15 {
            long(&mut out, len - 4 - 15);
        }
        out.push(((tail.len().min(15)) as u8) << 4);
        if tail.len() >= 15 {
            long(&mut out, tail.len() - 15);
        }
        out.extend_from_slice(tail);
        out
    }

    #[test]
    fn the_backups_of_firefox_are_unpacked_and_read() {
        // Literals, a copy from before that runs into itself, and literals to end with.
        assert_eq!(unlz4(&lz4((b"abc", 3, 9, b"!")), 13).unwrap(), b"abcabcabcabc!");
        assert_eq!(unlz4(&lz4((b"x", 1, 300, b"")), 301).unwrap(), vec![b'x'; 301]);
        let long: Vec<u8> = (0..400u32).map(|i| (i % 251) as u8).collect();
        let mut want = long.clone();
        want.extend_from_slice(&long[380..400]);
        want.extend_from_slice(b"end of it all, this is");
        assert_eq!(unlz4(&lz4((&long, 20, 20, b"end of it all, this is")), want.len()).unwrap(), want);
        // A copy from before the beginning, and a block cut short, are refused.
        assert_eq!(unlz4(&lz4((b"abc", 4, 9, b"!")), 13), None);
        assert_eq!(unlz4(&[0xF0, 255], 10), None);
        assert_eq!(unlz4(&[0x30, b'a'], 10), None);

        let json = r#"{"guid":"root________","title":"","type":"text/x-moz-place-container","root":"placesRoot","children":[
            {"guid":"menu________","title":"menu","type":"text/x-moz-place-container","root":"bookmarksMenuFolder","children":[
                {"title":"In the menu","type":"text/x-moz-place","uri":"https://menu.example/?q=%s","dateAdded":1700000000000000,"tags":"one,Two words","keyword":"M"},
                {"type":"text/x-moz-place-separator"}]},
            {"guid":"toolbar_____","title":"toolbar","type":"text/x-moz-place-container","root":"toolbarFolder","children":[
                {"title":"Folder","type":"text/x-moz-place-container","dateAdded":1700000001000000,"children":[
                    {"title":"Deep","type":"text/x-moz-place","uri":"https://deep.example/"},
                    {"title":"Recent","type":"text/x-moz-place","uri":"place:sort=8&maxResults=10"}]}]},
            {"guid":"unfiled_____","title":"unfiled","type":"text/x-moz-place-container","root":"unfiledBookmarksFolder","children":[
                {"title":"Loose","type":"text/x-moz-place","uri":"https://loose.example/"}]},
            {"guid":"mobile______","title":"mobile","type":"text/x-moz-place-container","root":"mobileFolder"}]}"#;
        // Packed as Firefox packs it: here the whole of it as one run of literals.
        let mut file = b"mozLz40\0".to_vec();
        file.extend_from_slice(&(json.len() as u32).to_le_bytes());
        file.push(0xF0);
        let mut n = json.len() - 15;
        while n >= 255 {
            file.push(255);
            n -= 255;
        }
        file.push(n as u8);
        file.extend_from_slice(json.as_bytes());
        let read = from_firefox(&file).unwrap();
        assert_eq!((names(&read.bar), names(&read.other)), (vec!["[Folder: Deep]".to_string()], vec!["In the menu".to_string(), "---".to_string(), "Loose".to_string()]));
        assert_eq!((read.other[0].added, read.bar[0].added), (1700000000, 1700000001));
        assert_eq!((read.other[0].tags.join("|"), read.other[0].keyword.as_str()), ("one|Two words".to_string(), "m"));
        assert_eq!((from_firefox(b"mozLz40\0\x05\0\0\0\xF0"), from_firefox(b"not one"), from_firefox_json("{\"type\":\"other\"}")), (None, None, None));
    }

    /// How many bookmarks the browsers of this machine have, for a look by hand (`--ignored`).
    /// It says numbers and nothing else, and keeps nothing.
    #[test]
    #[ignore]
    fn count_what_is_installed_here() {
        let dir = |v: &str| std::env::var_os(v).map(PathBuf::from);
        for f in installed_in(Kept::Bookmarks, dir("LOCALAPPDATA").as_deref(), dir("APPDATA").as_deref(), dir("USERPROFILE").or_else(|| dir("HOME")).as_deref()) {
            println!("{}: {:?}", f.name, read_file(&f.path).map(|r| (r.bar.len(), r.other.len(), r.count(), r.scripts())).map_err(|_| "could not be read"));
        }
    }

    /// What Safari keeps in `Bookmarks.plist`.
    fn safari() -> Value {
        let leaf = |title: &str, url: &str| serde_json::json!({ "WebBookmarkType": "WebBookmarkTypeLeaf", "URLString": url, "URIDictionary": { "title": title }, "WebBookmarkUUID": "x" });
        let list = |title: &str, kids: Value| serde_json::json!({ "WebBookmarkType": "WebBookmarkTypeList", "Title": title, "Children": kids });
        let mut read = leaf("To read", "https://read.example/");
        read["ReadingList"] = serde_json::json!({ "DateAdded": 1000.0, "PreviewText": "A beginning" });
        serde_json::json!({ "WebBookmarkType": "WebBookmarkTypeList", "Title": "", "WebBookmarkFileVersion": 1, "Children": [
            { "WebBookmarkType": "WebBookmarkTypeProxy", "Title": "History", "WebBookmarkIdentifier": "History" },
            list("BookmarksBar", serde_json::json!([leaf("Café", "https://bar.example/"), list("Folder", serde_json::json!([leaf("Gadget", "javascript:void(0)")]))])),
            list("BookmarksMenu", serde_json::json!([leaf("In the menu", "https://menu.example/")])),
            list("com.apple.ReadingList", serde_json::json!([read])),
        ] })
    }

    #[test]
    fn the_bookmarks_of_safari_are_read() {
        let read = from_safari(&super::super::plist::read(&super::super::plist::tests::binary(&safari())).unwrap()).unwrap();
        assert_eq!((names(&read.bar), names(&read.other)), (vec!["Café".to_string(), "[Folder: Gadget]".to_string()], vec!["In the menu".to_string(), "[Reading list: To read]".to_string()]));
        assert_eq!((read.scripts(), read.other[1].kids[0].added), (1, 978_307_200 + 1000));
        assert_eq!(from_safari(&serde_json::json!({ "Other": 1 })), None);
        // The file it exports: no list around the whole, and its bar known by its name.
        let html = "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<HTML>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<Title>Bookmarks</Title>\n<H1>Bookmarks</H1>\n\
            <DT><H3 FOLDED>Favorites</H3>\n<DL><p>\n<DT><A HREF=\"https://bar.example/\">On the bar</A>\n<DT><H3 FOLDED>Favorites</H3>\n<DL><p>\n<DT><A HREF=\"https://deep.example/\">Deep</A>\n</DL><p>\n</DL><p>\n\
            <DT><H3 FOLDED>Bookmarks Menu</H3>\n<DL><p>\n<DT><A HREF=\"https://menu.example/\">In the menu</A>\n</DL><p>\n<DT><A HREF=\"https://loose.example/\">Loose</A>\n\
            <DT><H3 FOLDED id=\"com.apple.ReadingList\">Reading List</H3>\n<DL><p>\n</DL><p>\n</HTML>";
        let read = from_html(html).unwrap();
        assert_eq!((names(&read.bar), names(&read.other)), (vec!["On the bar".to_string(), "[Favorites: Deep]".to_string()], vec!["[Bookmarks Menu: In the menu]".to_string(), "Loose".to_string(), "[Reading List: ]".to_string()]));
    }

    #[test]
    fn the_browsers_installed_are_found_and_their_files_read() {
        let t = crate::places::store::tests::Temp::new("installed");
        let (local, roaming, home) = (t.0.join("Local"), t.0.join("Roaming"), t.0.join("home"));
        let put = |path: PathBuf, bytes: &[u8]| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            path
        };
        assert_eq!(installed_in(Kept::Bookmarks, Some(&local), Some(&roaming), Some(&home)), []);
        let chrome = put(local.join("Google").join("Chrome").join("User Data").join("Default").join("Bookmarks"), CHROME.as_bytes());
        let opera = put(roaming.join("Opera Software").join("Opera Stable").join("Bookmarks"), CHROME.as_bytes());
        let edge = put(home.join(".config").join("microsoft-edge").join("Default").join("Bookmarks"), CHROME.as_bytes());
        let backups = roaming.join("Mozilla").join("Firefox").join("Profiles").join("abcd1234.default-release").join("bookmarkbackups");
        put(backups.join("bookmarks-2026-01-01_12_abc.jsonlz4"), b"older");
        std::thread::sleep(std::time::Duration::from_millis(30));
        let firefox = put(backups.join("bookmarks-2026-02-01_13_def.jsonlz4"), b"mozLz40\0");
        put(backups.join("notes.txt"), b"not a backup");
        let found = installed_in(Kept::Bookmarks, Some(&local), Some(&roaming), Some(&home));
        assert_eq!(found, [Found { name: "Chrome", path: chrome.clone() }, Found { name: "Edge", path: edge }, Found { name: "Opera", path: opera }, Found { name: "Firefox", path: firefox.clone() }]);
        // Each file is read as what it is; what cannot be read says so.
        assert_eq!(read_file(&chrome).unwrap().count(), 4);
        let html = put(t.0.join("exported.html"), format!("\u{feff}{EXPORTED}").as_bytes());
        assert_eq!(read_file(&html).unwrap().count(), 5);
        assert!(read_file(&firefox).unwrap_err().contains("not a file of bookmarks"));
        assert!(read_file(&t.0.join("missing.html")).is_err());
        let safari = put(home.join("Library").join("Safari").join("Bookmarks.plist"), &super::super::plist::tests::binary(&safari()));
        assert_eq!(installed_in(Kept::Bookmarks, None, None, Some(&home)).last(), Some(&Found { name: "Safari", path: safari.clone() }));
        assert_eq!(read_file(&safari).unwrap().count(), 4);
        // With a database there, Firefox's bookmarks are those of now; and if it cannot be read, those of the backup.
        let places = roaming.join("Mozilla").join("Firefox").join("Profiles").join("abcd1234.default-release").join("places.sqlite");
        std::fs::copy(super::super::sqlite::tests::sample("firefox.db"), &places).unwrap();
        assert_eq!(installed_in(Kept::Bookmarks, None, Some(&roaming), None).last(), Some(&Found { name: "Firefox", path: places.clone() }));
        assert_eq!(read_file(&places).unwrap().count(), 5);
        put(places.clone(), b"not a database");
        put(backups.join("bookmarks-2026-03-01_13_ghi.json"), br#"{"type":"text/x-moz-place-container","children":[{"root":"toolbarFolder","type":"text/x-moz-place-container","children":[{"title":"Kept","type":"text/x-moz-place","uri":"https://kept.example/"}]}]}"#);
        assert_eq!(names(&read_file(&places).unwrap().bar), ["Kept"]);
        // Their histories are beside their bookmarks.
        let (old, new) = (put(local.join("Google").join("Chrome").join("User Data").join("Default").join("History"), b"x"), put(home.join("Library").join("Safari").join("History.db"), b"x"));
        assert_eq!(installed_in(Kept::History, Some(&local), Some(&roaming), Some(&home)), [Found { name: "Chrome", path: old }, Found { name: "Firefox", path: places }, Found { name: "Safari", path: new }]);
        assert!(installed(Kept::Bookmarks).is_empty() && installed(Kept::History).is_empty(), "a test never looks at the machine's own browsers");
    }
}
