//! What an extension may do, in words for its user. Its manifest says it in match patterns and
//! the names of permissions.

use super::Extension;
use serde_json::{json, Value};

/// What the permissions let an extension do. Those that are not here are shown by their name.
const MEANS: &[(&str, &str)] = &[
    ("activeTab", "Read and change the page on show when you use the extension"),
    ("alarms", "Do things at set times"),
    ("background", "Run while no window is open"),
    ("bookmarks", "Read and change your bookmarks"),
    ("browserSettings", "Change the settings of the browser"),
    ("browsingData", "Clear your browsing data"),
    ("clipboardRead", "Read what you copied"),
    ("clipboardWrite", "Change what is on the clipboard"),
    ("contentSettings", "Change what sites may use: cookies, scripts, the camera"),
    ("contextMenus", "Add entries to the menu of the right mouse button"),
    ("cookies", "Read and change the cookies of its sites"),
    ("debugger", "Look into every page and steer it, as the developer tools do"),
    ("declarativeContent", "Go by what is on the page on show"),
    ("declarativeNetRequest", "Block what pages ask for"),
    ("declarativeNetRequestFeedback", "See which requests it blocked"),
    ("declarativeNetRequestWithHostAccess", "Block and change what its sites ask for"),
    ("desktopCapture", "Record your screen"),
    ("devtools", "Add to the developer tools"),
    ("downloads", "Read and change your downloads"),
    ("downloads.open", "Open files you downloaded"),
    ("find", "Look for text in pages"),
    ("geolocation", "Know where you are"),
    ("history", "Read and change your history"),
    ("identity", "Know which account you are signed in with"),
    ("idle", "Know when you are away from the computer"),
    ("management", "See and change your other extensions"),
    ("menus", "Add entries to the menu of the right mouse button"),
    ("nativeMessaging", "Talk to other programs on this computer"),
    ("notifications", "Show you notifications"),
    ("offscreen", "Work in a page you do not see"),
    ("pageCapture", "Save pages as files"),
    ("privacy", "Change the privacy settings"),
    ("proxy", "Send everything you do on the web by another way, and read it"),
    ("scripting", "Run scripts in the pages of its sites"),
    ("search", "Search with your search engine"),
    ("sessions", "See the tabs you closed"),
    ("sidePanel", "Show a panel beside the page"),
    ("storage", "Keep data of its own on this computer"),
    ("system.cpu", "Know what processor this computer has"),
    ("system.memory", "Know how much memory this computer has"),
    ("system.storage", "Know which disks this computer has"),
    ("tabCapture", "Record what is in a tab"),
    ("tabGroups", "See and change groups of tabs"),
    ("tabHide", "Hide tabs"),
    ("tabs", "See the address and title of every tab"),
    ("topSites", "See the sites you go to most"),
    ("tts", "Read text aloud"),
    ("unlimitedStorage", "Keep as much data on this computer as it likes"),
    ("webNavigation", "See every page you go to"),
    ("webRequest", "See what pages ask for"),
    ("webRequestBlocking", "Block and change what pages ask for"),
];

/// Parts of an extension that are not run yet, by what the manifest calls them.
const LACKS: &[(&[&str], &str)] = &[
    (&["background"], "what it does in the background"),
    (&["action", "browser_action", "page_action"], "its button in the toolbar"),
    (&["options_ui", "options_page"], "its page of options"),
    (&["declarative_net_request"], "its blocking of requests"),
    (&["commands"], "its keyboard shortcuts"),
    (&["side_panel", "sidebar_action"], "its side panel"),
    (&["devtools_page"], "its part of the developer tools"),
    (&["chrome_url_overrides"], "its own new tab"),
];

/// More sites than this are counted, and not named.
const NAMED: usize = 12;

/// The sites of match patterns, one after the other as a sentence would have them.
fn sites<'a>(patterns: impl Iterator<Item = &'a str>) -> Option<String> {
    let (mut every, mut files, mut some) = (false, false, Vec::<String>::new());
    for p in patterns {
        if p == "<all_urls>" {
            (every, files) = (true, true);
            continue;
        }
        let Some((scheme, rest)) = p.split_once("://") else { continue };
        let host = rest.split('/').next().unwrap_or("");
        match (scheme, host) {
            ("file", _) => files = true,
            (_, "*") => every = true,
            ("*" | "http" | "https" | "ws" | "wss" | "ftp", _) => {
                let name = match host.strip_prefix("*.") {
                    // All that ends so: a whole country's sites, say.
                    Some(base) if !base.contains('.') && base != "localhost" => format!("every site that ends in .{base}"),
                    Some(base) => format!("{base} and its subdomains"),
                    None => host.to_string(),
                };
                let name = plain(&name, 120);
                if !name.is_empty() && !some.contains(&name) {
                    some.push(name);
                }
            }
            _ => {}
        }
    }
    if every {
        some = vec!["every site".to_string()];
    }
    if some.len() > NAMED {
        let more = some.len() - NAMED;
        some.truncate(NAMED);
        some.push(format!("{more} more"));
    }
    if files {
        some.push("files you open from this computer".to_string());
    }
    let last = some.pop()?;
    Some(if some.is_empty() { last } else { format!("{} and {last}", some.join(", ")) })
}

/// Words out of a package as they can be shown: on one line, no longer than that, and without the
/// signs that turn the text after them round or are not seen.
pub fn plain(s: &str, most: usize) -> String {
    let unseen = |c: char| matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let seen: String = s.chars().filter(|&c| !unseen(c)).map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c }).collect();
    let words = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= most {
        return words;
    }
    words.chars().take(most).chain(['\u{2026}']).collect()
}

/// What an extension may do: what it does here (`may`), what it asks for that no extension is
/// given yet (`asks`), and which parts of it are not run yet (`lacks`).
pub fn rights(e: &Extension) -> Value {
    let m: Value = serde_json::from_str(&e.manifest).unwrap_or(Value::Null);
    let names = |k: &str| m[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
    let (mut may, mut asks) = (Vec::new(), Vec::new());
    let of = |js: bool| e.scripts.iter().filter(move |c| c.js.is_empty() != js).flat_map(|c| c.matches.iter().map(String::as_str));
    let (read, styled) = (sites(of(true)), sites(of(false)));
    if let Some(s) = &read {
        may.push(format!("Read and change what you see and type on {s}"));
    }
    if let Some(s) = styled.filter(|s| Some(s) != read.as_ref()) {
        may.push(format!("Change how {s} looks"));
    }
    // Its scripts can, whether the manifest asks for it or not.
    if read.is_some() {
        may.push("Keep data of its own on this computer".to_string());
    }
    // Manifest V2 has the sites among the permissions.
    let asked: Vec<String> = ["permissions", "host_permissions"].into_iter().flat_map(names).collect();
    if let Some(s) = sites(asked.iter().map(String::as_str)).filter(|s| Some(s) != read.as_ref()) {
        asks.push(format!("Read and change everything on {s}"));
    }
    for p in asked.iter().filter(|p| !p.contains("://") && *p != "<all_urls>") {
        let means = MEANS.iter().find(|x| x.0 == p).map_or_else(|| format!("Use \u{201c}{}\u{201d}", plain(p, 60)), |x| x.1.to_string());
        if !may.contains(&means) && !asks.contains(&means) && asks.len() < 60 {
            asks.push(means);
        }
    }
    let lacks: Vec<&str> = LACKS.iter().filter(|l| l.0.iter().any(|k| !m[*k].is_null())).map(|l| l.1).collect();
    json!({ "may": may, "asks": asks, "lacks": lacks })
}

/// The icon as an address that holds the picture: the one nearest above the size it is shown at, or the largest.
pub fn icon(e: &Extension) -> Option<String> {
    const SHOWN: u32 = 48;
    let m: Value = serde_json::from_str(&e.manifest).ok()?;
    let mut all: Vec<(u32, &str)> = m["icons"].as_object()?.iter().filter_map(|(size, f)| Some((size.parse().ok()?, f.as_str()?))).collect();
    all.sort();
    let (_, file) = *all.iter().find(|i| i.0 >= SHOWN).or(all.last())?;
    let file = file.trim_start_matches("./").trim_start_matches('/');
    let bytes = e.files.get(file).filter(|b| b.len() <= 512 * 1024)?;
    let kind = match file.rsplit('.').next()?.to_ascii_lowercase().as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpeg",
        "gif" => "gif",
        "webp" => "webp",
        "svg" => "svg+xml",
        _ => return None,
    };
    Some(format!("data:image/{kind};base64,{}", crate::socket::base64(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn of(manifest: &str) -> Extension {
        let files = [("manifest.json".to_string(), manifest.as_bytes().to_vec()), ("i/16.png".to_string(), b"small".to_vec()), ("i/64.png".to_string(), b"right".to_vec())];
        Extension::from_files(files.into_iter().collect(), Path::new("x")).unwrap()
    }

    fn list(v: &Value) -> Vec<&str> {
        v.as_array().unwrap().iter().filter_map(Value::as_str).collect()
    }

    #[test]
    fn what_an_extension_may_do_is_put_in_words() {
        let e = of(r#"{"manifest_version": 3, "name": "N", "permissions": ["storage", "tabs", "somethingNew"], "host_permissions": ["https://api.example/*"],
            "content_scripts": [{"matches": ["*://*.example.org/*", "https://one.example/docs/*", "https://one.example/more/*", "*://*.uk/*"], "js": ["a.js"]}, {"matches": ["<all_urls>"], "css": ["a.css"]}],
            "action": {}, "background": {"service_worker": "b.js"}}"#);
        let r = rights(&e);
        assert_eq!(list(&r["may"]), ["Read and change what you see and type on example.org and its subdomains, one.example and every site that ends in .uk", "Change how every site and files you open from this computer looks", "Keep data of its own on this computer"]);
        assert_eq!(list(&r["asks"]), ["Read and change everything on api.example", "See the address and title of every tab", "Use \u{201c}somethingNew\u{201d}"]);
        assert_eq!(list(&r["lacks"]), ["what it does in the background", "its button in the toolbar"]);
        // One wide pattern among narrow ones is what counts, and Manifest V2 has sites among the permissions.
        let e = of(r#"{"manifest_version": 2, "name": "N", "permissions": ["cookies", "http://*/*", "https://a.example/*"]}"#);
        let r = rights(&e);
        assert!(list(&r["may"]).is_empty());
        assert_eq!(list(&r["asks"]), ["Read and change everything on every site", "Read and change the cookies of its sites"]);
        let many: Vec<String> = (0..20).map(|i| format!("https://s{i}.example/*")).collect();
        assert!(sites(many.iter().map(String::as_str)).unwrap().ends_with("s11.example and 8 more"));
    }

    #[test]
    fn words_of_a_package_are_made_fit_to_show() {
        assert_eq!(plain("  Good\n\u{202e}name\u{200b} ", 50), "Good name");
        assert_eq!(plain("abcdef", 3), "abc\u{2026}");
    }

    #[test]
    fn the_icon_is_the_one_that_fits() {
        let e = of(r#"{"manifest_version": 3, "name": "N", "icons": {"16": "i/16.png", "64": "/i/64.png", "128": "gone.png"}}"#);
        assert_eq!(icon(&e).unwrap(), format!("data:image/png;base64,{}", crate::socket::base64(b"right")));
        assert_eq!(icon(&of(r#"{"manifest_version": 3, "name": "N", "icons": {"16": "i/16.png"}}"#)).unwrap(), format!("data:image/png;base64,{}", crate::socket::base64(b"small")), "the largest, if none is large enough");
        assert_eq!(icon(&of(r#"{"manifest_version": 3, "name": "N"}"#)), None);
    }
}
