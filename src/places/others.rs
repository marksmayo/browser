//! The history of other browsers, read from the databases they keep it in (see `sqlite`): that of
//! Chrome and its kin (`History`), of Firefox (`places.sqlite`) and of Safari (`History.db`).
//! Firefox has its bookmarks in the same file, and those are read here too.
//!
//! What counts as a visit is what those browsers themselves list: not what was loaded in a frame,
//! nor an address that only sent on to another, nor what they hide. What was done in a private
//! window is not in these files at all.

use super::port::Read;
use super::sqlite::{Db, Val};
use super::store::{self, flat, tags_of, How, Node};
use crate::map::HashMap;
use std::path::Path;
use url::Url;

/// An address longer than this is left where it is, and a title is cut.
const MOST_ADDRESS: usize = 64 << 10;
const MOST_TITLE: usize = 1000;
/// Folders deeper in others than this are not gone into.
const MOST_DEEP: usize = 100;

/// Where somebody has been, as another browser has it.
#[derive(Debug, Default, PartialEq)]
pub struct Past {
    /// Addresses, each with its title.
    pub places: Vec<(String, String)>,
    /// Visits in the order of their times: which place, when and how.
    pub visits: Vec<(usize, i64, How)>,
    /// How many visits were from before the time asked for.
    pub older: usize,
}

/// A visit as it stands in the file: the place by its number there.
struct Seen {
    place: i64,
    at: i64,
    how: How,
    /// Safari has titles with the visits.
    title: Option<String>,
}

/// An address as it is written down here, if it is one that is.
fn address(url: &str) -> Option<String> {
    if url.len() > MOST_ADDRESS {
        return None;
    }
    Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https" | "file")).map(|u| u.to_string()).filter(|u| !u.contains(char::is_control))
}

fn title(t: &str) -> String {
    flat(&t.chars().take(MOST_TITLE).collect::<String>())
}

/// Read the history in a file, from one time to another.
pub fn read_file(path: &Path, from: i64, to: i64) -> Result<Past, String> {
    let none = || format!("{}: no history that Swish can read", path.display());
    let kept = path.ends_with("Safari/History.db") && std::fs::File::open(path).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
    if kept {
        return Err("macOS keeps Safari's history from other programs: give Swish Full Disk Access in System Settings".to_string());
    }
    of(&Db::open(path)?, from, to).ok_or_else(none)
}

fn of(db: &Db, from: i64, to: i64) -> Option<Past> {
    let mut places: HashMap<i64, (String, String)> = HashMap::default();
    let mut seen: Vec<Seen> = Vec::new();
    let mut older = 0;
    let mut place = |id: &Val, url: &Val, name: &Val| {
        if let (Some(id), Some(url)) = (id.int(), url.text().and_then(address)) {
            places.insert(id, (url, name.text().map(title).unwrap_or_default()));
        }
    };
    let mut visit = |place: &Val, at: Option<i64>, how: How, title: Option<String>| match (place.int(), at) {
        (Some(_), Some(at)) if at < from => older += 1,
        (Some(place), Some(at)) if at <= to => seen.push(Seen { place, at, how, title }),
        _ => {}
    };
    if db.has("urls") && db.has("visits") {
        db.each("urls", &["id", "url", "title", "hidden"], |v| {
            if v[3].int().unwrap_or(0) == 0 {
                place(&v[0], &v[1], &v[2]);
            }
        })?;
        db.each("visits", &["url", "visit_time", "transition"], |v| {
            let how = v[2].int().unwrap_or(0) as u32;
            // The last of a row of addresses that sent on to one another is where it led. Of the kinds
            // in the low byte, 3 and 4 are frames, 8 is a page loaded again, and 10 is made up.
            if how & 0x2000_0000 == 0 || matches!(how & 255, 3 | 4 | 8 | 10) {
                return;
            }
            let how = match how & 255 {
                1 | 5 | 9 => How::Typed,
                2 => How::Marked,
                _ => How::Link,
            };
            // Millionths of a second since 1601.
            visit(&v[0], v[1].int().map(|t| t.div_euclid(1_000_000) - 11_644_473_600), how, None);
        })?;
    } else if db.has("moz_places") && db.has("moz_historyvisits") {
        db.each("moz_places", &["id", "url", "title", "hidden"], |v| {
            if v[3].int().unwrap_or(0) == 0 {
                place(&v[0], &v[1], &v[2]);
            }
        })?;
        db.each("moz_historyvisits", &["place_id", "visit_date", "visit_type"], |v| {
            let how = match v[2].int() {
                Some(1 | 5 | 6) => How::Link,
                Some(2) => How::Typed,
                Some(3) => How::Marked,
                // In frames, of files that were kept, and of pages loaded again.
                _ => return,
            };
            // Millionths of a second since 1970.
            visit(&v[0], v[1].int().map(|t| t.div_euclid(1_000_000)), how, None);
        })?;
    } else if db.has("history_items") && db.has("history_visits") {
        db.each("history_items", &["id", "url"], |v| place(&v[0], &v[1], &Val::Null))?;
        db.each("history_visits", &["history_item", "visit_time", "title", "load_successful", "synthesized", "redirect_destination"], |v| {
            if v[3].int() == Some(0) || v[4].int().is_some_and(|m| m != 0) || v[5].int().is_some() {
                return;
            }
            // Seconds since 2001.
            visit(&v[0], v[1].real().map(|t| (t + 978_307_200.0).floor() as i64), How::Link, v[2].text().map(title));
        })?;
    } else {
        return None;
    }
    seen.retain(|v| places.contains_key(&v.place));
    seen.sort_by_key(|v| v.at);
    seen.drain(..seen.len().saturating_sub(store::MOST_VISITS));
    let (mut out, mut at): (Past, HashMap<i64, usize>) = (Past { older, ..Past::default() }, HashMap::default());
    for v in seen {
        let Some(i) = at.get(&v.place).copied().or_else(|| {
            out.places.push(places.remove(&v.place)?);
            at.insert(v.place, out.places.len() - 1);
            Some(out.places.len() - 1)
        }) else {
            continue;
        };
        // The latest title is the one it goes by.
        if let Some(t) = v.title.filter(|t| !t.is_empty()) {
            out.places[i].1 = t;
        }
        out.visits.push((i, v.at, v.how));
    }
    Some(out)
}

/// The bookmarks in Firefox's `places.sqlite`.
pub fn firefox_marks(path: &Path) -> Result<Read, String> {
    marks(&Db::open(path)?).ok_or_else(|| format!("{}: no bookmarks that Swish can read", path.display()))
}

struct Mark {
    id: i64,
    position: i64,
    guid: String,
    kind: i64,
    place: Option<i64>,
    title: String,
    added: i64,
}

fn marks(db: &Db) -> Option<Read> {
    let mut kids: HashMap<i64, Vec<Mark>> = HashMap::default();
    db.each("moz_bookmarks", &["id", "type", "fk", "parent", "position", "title", "dateAdded", "guid"], |v| {
        let (Some(id), Some(kind), Some(parent)) = (v[0].int(), v[1].int(), v[3].int()) else { return };
        let mark = Mark { id, kind, place: v[2].int(), position: v[4].int().unwrap_or(0), title: v[5].text().map(title).unwrap_or_default(), added: v[6].int().unwrap_or(0).div_euclid(1_000_000).max(0), guid: v[7].text().unwrap_or("").to_string() };
        kids.entry(parent).or_default().push(mark);
    })?;
    kids.values_mut().for_each(|k| k.sort_by_key(|m| m.position));
    let wanted: crate::map::HashSet<i64> = kids.values().flatten().filter_map(|m| m.place).collect();
    let mut places: HashMap<i64, Node> = HashMap::default();
    db.each("moz_places", &["id", "url"], |v| {
        if let (Some(id), Some(url)) = (v[0].int().filter(|id| wanted.contains(id)), v[1].text()) {
            if url.len() <= MOST_ADDRESS && !url.starts_with("place:") && store::may_mark(url) {
                places.insert(id, Node { url: Some(url.to_string()), ..Node::default() });
            }
        }
    })?;
    // (Not in every version of the file.)
    db.each("moz_keywords", &["keyword", "place_id", "post_data"], |v| {
        // One for a form that is sent, not gone to, would be of no use here.
        if let (Some(word), Some(p), None | Some("")) = (v[0].text(), v[1].int().and_then(|p| places.get_mut(&p)), v[2].text()) {
            p.keyword = word.to_lowercase();
        }
    });
    const ROOTS: [&str; 5] = ["toolbar_____", "menu________", "unfiled_____", "mobile______", "tags________"];
    let roots: Vec<Mark> = kids.values_mut().flat_map(|k| k.extract_if(.., |m| ROOTS.contains(&m.guid.as_str()))).collect();
    let root = |name: &str| roots.iter().find(|m| m.guid == name).map(|m| m.id);
    // A tag is a folder with the places that have it.
    for tag in root("tags________").and_then(|t| kids.remove(&t)).unwrap_or_default() {
        for m in kids.remove(&tag.id).unwrap_or_default() {
            if let Some(p) = m.place.and_then(|p| places.get_mut(&p)) {
                p.tags = tags_of(&[p.tags.join(","), tag.title.clone()].join(","));
            }
        }
    }
    // Each folder is taken out as it is gone into: one that is inside itself is not come to again.
    fn inside(id: i64, deep: usize, kids: &mut HashMap<i64, Vec<Mark>>, places: &HashMap<i64, Node>) -> Vec<Node> {
        let mut out = Vec::new();
        for m in kids.remove(&id).filter(|_| deep < MOST_DEEP).unwrap_or_default() {
            out.extend(match m.kind {
                1 => m.place.and_then(|p| places.get(&p)).map(|p| Node { title: m.title, added: m.added, ..p.clone() }),
                2 => Some(Node { title: m.title, added: m.added, kids: inside(m.id, deep + 1, kids, places), ..Node::default() }),
                3 => Some(Node::rule(m.added)),
                _ => None,
            });
        }
        out
    }
    let mut read = Read { bar: inside(root("toolbar_____")?, 0, &mut kids, &places), ..Read::default() };
    for name in ["menu________", "unfiled_____"] {
        read.other.extend(root(name).map(|id| inside(id, 0, &mut kids, &places)).unwrap_or_default());
    }
    if let Some(phone) = root("mobile______").map(|id| inside(id, 0, &mut kids, &places)).filter(|k| !k.is_empty()) {
        read.other.push(Node { title: "Mobile bookmarks".to_string(), kids: phone, ..Node::default() });
    }
    Some(read)
}

#[cfg(test)]
mod tests {
    use super::super::sqlite::tests::sample;
    use super::*;

    /// The time of the latest visits in the samples.
    const AT: i64 = 1_780_000_000;

    /// The visits of a sample, each with how long before that time it was.
    fn told(name: &str) -> (Vec<String>, usize) {
        let past = read_file(&sample(name), AT - 90 * store::DAY, AT + store::DAY).unwrap();
        (past.visits.iter().map(|v| format!("{} {:?} {} | {}", AT - v.1, v.2, &past.places[v.0].0[..past.places[v.0].0.len().min(40)], past.places[v.0].1)).collect(), past.older)
    }

    #[test]
    fn the_history_of_chrome_and_its_kin_is_read() {
        let (visits, older) = told("chrome.db");
        assert_eq!(
            visits,
            [
                "100 Typed https://news.example/ | News <of> today",
                "80 Marked https://mail.example/inbox | Inbox (3)",
                // The address before it sent on to this one, and is not listed.
                "60 Link https://news.example/ | News <of> today",
                "40 Typed https://long.example/?q=xxxxxxxxxxxxxxxx | Long",
                "30 Link file:///C:/papers/one.html | One",
                "0 Link https://mail.example/inbox | Inbox (3)",
            ]
        );
        assert_eq!(older, 1);
    }

    #[test]
    fn the_history_of_firefox_and_of_safari_is_read() {
        let (visits, older) = told("firefox.db");
        assert_eq!(visits, ["100 Typed https://fox.example/ | Fox", "90 Link https://fox.example/den | ", "80 Marked https://fox.example/ | Fox", "10 Link https://fox.example/den | "]);
        assert_eq!(older, 0);
        let (visits, older) = told("safari.db");
        assert_eq!(visits, ["100 Link https://apple.example/ | New name", "50 Link https://apple.example/ | New name", "40 Link https://pear.example/ | "]);
        assert_eq!(older, 0);
        // What is some other database says so, and what is none.
        assert!(read_file(&sample("kinds.db"), 0, AT).unwrap_err().contains("no history"));
        assert!(read_file(&sample("make.py"), 0, AT).unwrap_err().contains("not a database"));
        assert_eq!(read_file(&sample("safari.db"), AT, AT + 1).unwrap(), Past { older: 3, ..Past::default() });
    }

    #[test]
    fn the_bookmarks_in_firefoxs_own_file_are_read() {
        fn names(kids: &[Node]) -> String {
            kids.iter().map(|k| if k.rule { "---".to_string() } else if k.is_folder() { format!("[{}: {}]", k.title, names(&k.kids)) } else { k.title.clone() }).collect::<Vec<_>>().join(", ")
        }
        let read = firefox_marks(&sample("firefox.db")).unwrap();
        assert_eq!((names(&read.bar), names(&read.other)), ("The fox, ---, The den, [Folder: Find]".to_string(), "Form, Gadget".to_string()));
        assert_eq!((read.bar[0].tags.join("|"), read.bar[0].url.as_deref(), read.bar[0].added), ("red|quick".to_string(), Some("https://fox.example/"), AT - 11));
        assert_eq!((read.bar[3].kids[0].keyword.as_str(), read.other[0].keyword.as_str(), read.other[1].is_script(), read.count()), ("find", "", true, 5));
        assert!(firefox_marks(&sample("chrome.db")).is_err());
    }
}
