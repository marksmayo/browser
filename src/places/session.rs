//! The windows as they are on the disk: those that are open, each in a file of its own that is
//! written as it changes, and the tabs and windows closed lately.
//!
//! An open window is `windows/NAME.json` in the profile, and beside it `NAME.lock`, which the
//! window's process holds for as long as it lives: the system lets go of it however the process
//! ends. So a file whose lock can be had is of a window that did not close properly, and is the
//! one to bring back. No two windows ever write to the same file. What is closed goes to
//! `closed.json`, which all windows share, with the profile's lock held.
//!
//! What a window is, is JSON: `{"at", "active", "place", "tabs": [TAB]}`, and a tab is `{"title",
//! "pos", "zoom", "list": [{"u", "s", "y", "m", "f", "t"}]}`: the addresses it has been to, each
//! with its state, scroll, whether its scripts see to that, its fields, and when it was gone to.

use super::store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const WINDOWS: &str = "windows";
const CLOSED: &str = "closed.json";
const FORGOTTEN: &str = "forgotten";
/// So many closed tabs and windows are kept.
const MOST_TABS: usize = 25;
const MOST_WINDOWS: usize = 8;
/// A file longer than this was not written here, and is not read.
const MOST_FILE: u64 = 64 << 20;
/// Windows that close within this of one another, in milliseconds, were closed as one.
const TOGETHER: i64 = 3000;

/// Counts what was forgotten by this process, so that its window knows when to look.
static GONE: AtomicU64 = AtomicU64::new(0);

pub fn gone() -> u64 {
    GONE.load(Ordering::Relaxed)
}

/// The time in milliseconds.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn read(path: &Path) -> Option<Value> {
    if std::fs::metadata(path).ok()?.len() > MOST_FILE {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// A window of a file: as it was last written, or the time before if that makes no sense.
fn read_window(json: &Path) -> Option<Value> {
    [json.to_path_buf(), json.with_extension("bak")].iter().find_map(|p| read(p).filter(|v| tabs_of(v) > 0))
}

/// How many tabs a window has that can be brought back.
pub fn tabs_of(window: &Value) -> usize {
    window["tabs"].as_array().map_or(0, |t| t.iter().filter(|t| !list_of(t).is_empty()).count())
}

/// The places a tab has been to, as they are kept now or were kept before (`urls`).
pub fn list_of(tab: &Value) -> &[Value] {
    tab["list"].as_array().or(tab["urls"].as_array()).map_or(&[], Vec::as_slice)
}

/// The address of one of them.
pub fn address_of(place: &Value) -> Option<&str> {
    place["u"].as_str().or(place.as_str())
}

/// When something was closed. It was once kept in seconds.
pub fn at_of(v: &Value) -> i64 {
    let at = v["at"].as_i64().unwrap_or(0);
    if at < 100_000_000_000 { at * 1000 } else { at }
}

// ---------------------------------------------------------------- open windows

/// The file of a window that is open: this process's own.
pub struct Live {
    dir: PathBuf,
    pub name: String,
    /// Held for as long as the window lives.
    lock: Option<std::fs::File>,
    last: String,
}

fn open_lock(dir: &Path, name: &str) -> Option<std::fs::File> {
    std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(format!("{name}.lock"))).ok()
}

impl Live {
    /// A file for a window that has just opened. It holds nothing until something is written.
    pub fn begin(profile: &Path) -> Option<Live> {
        let dir = profile.join(WINDOWS);
        std::fs::create_dir_all(&dir).ok()?;
        let name = new_name();
        let lock = open_lock(&dir, &name)?;
        lock.lock().ok()?;
        Some(Live { dir, name, lock: Some(lock), last: String::new() })
    }

    /// Take over the file of a window that is no more, and what it says. `None` if another window
    /// has it, or it is gone, or makes no sense.
    pub fn adopt(profile: &Path, name: &str) -> Option<(Live, Value)> {
        let dir = profile.join(WINDOWS);
        let json = dir.join(format!("{name}.json"));
        if name.contains(['/', '\\', '.', ':']) || !(json.exists() || json.with_extension("bak").exists()) {
            return None;
        }
        let lock = open_lock(&dir, name)?;
        lock.try_lock().ok()?;
        // Another may have had it in the meantime, and be done with it.
        let window = read_window(&json)?;
        Some((Live { dir, name: name.to_string(), lock: Some(lock), last: String::new() }, window))
    }

    fn json(&self) -> PathBuf {
        self.dir.join(format!("{}.json", self.name))
    }

    /// Write the window down, or that there is nothing in it to keep. What was written before is kept beside it.
    pub fn write(&mut self, window: Option<&Value>) {
        let Some(window) = window else {
            self.last.clear();
            let _ = std::fs::remove_file(self.json());
            let _ = std::fs::remove_file(self.json().with_extension("bak"));
            return;
        };
        let text = window.to_string();
        if text != self.last && store::replace(&self.json(), &text, Some(&self.json().with_extension("bak"))).is_ok() {
            self.last = text;
        }
    }

    /// The window closed properly: nothing of it stays.
    pub fn end(mut self) {
        self.write(None);
        self.lock = None;
        let _ = std::fs::remove_file(self.dir.join(format!("{}.lock", self.name)));
    }
}

fn new_name() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{:x}-{:x}-{}", now(), std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// A window that did not close properly.
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    pub name: String,
    pub tabs: usize,
}

/// The windows there is a file of, by name, and whether their processes are gone.
fn files(profile: &Path) -> Vec<(String, bool)> {
    let dir = profile.join(WINDOWS);
    let mut names: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|f| f.file_name().to_str().and_then(|n| n.strip_suffix(".json").or(n.strip_suffix(".bak"))).map(str::to_string)).collect();
    names.sort();
    names.dedup();
    names.into_iter().map(|n| (open_lock(&dir, &n).is_some_and(|l| l.try_lock().is_ok()), n)).map(|(dead, n)| (n, dead)).collect()
}

/// The windows that did not close properly, the oldest first. What cannot be read is cleared away.
pub fn left(profile: &Path) -> Vec<Left> {
    let mut out = Vec::new();
    for (name, dead) in files(profile) {
        if !dead {
            continue;
        }
        match read_window(&profile.join(WINDOWS).join(format!("{name}.json"))) {
            Some(w) => out.push(Left { name, tabs: tabs_of(&w) }),
            None => drop_file(profile, &name),
        }
    }
    out
}

fn drop_file(profile: &Path, name: &str) {
    for ext in ["json", "bak", "lock"] {
        let _ = std::fs::remove_file(profile.join(WINDOWS).join(format!("{name}.{ext}")));
    }
}

/// Clear away what windows that are gone have left and nobody will ask for: locks with nothing
/// to them and files half written, once they are a day old.
pub fn tidy(profile: &Path) {
    let dir = profile.join(WINDOWS);
    for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let (path, name) = (f.path(), f.file_name().to_string_lossy().into_owned());
        let old = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 86400));
        let alone = name.ends_with(".lock") && name != "places.lock" && !path.with_extension("json").exists() && !path.with_extension("bak").exists();
        if old && (alone && std::fs::File::options().write(true).open(&path).is_ok_and(|l| l.try_lock().is_ok()) || name.contains(".tmp-")) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Make a file of a window that is to be opened, for the process that will open it. Answers its name.
fn lay(profile: &Path, window: &Value) -> Option<String> {
    let dir = profile.join(WINDOWS);
    std::fs::create_dir_all(&dir).ok()?;
    let name = new_name();
    store::replace(&dir.join(format!("{name}.json")), &window.to_string(), None).ok()?;
    Some(name)
}

/// The user does not want these back: they are then among the windows closed lately.
pub fn dismiss(profile: &Path, left: &[Left]) {
    for l in left {
        if let Some((live, window)) = Live::adopt(profile, &l.name) {
            put_closed(profile, window);
            live.end();
        }
    }
}

// ---------------------------------------------------------------- what was closed

/// A tab or a window closed lately.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    pub at: i64,
    /// How many tabs the window had; `None` for a tab.
    pub window: Option<usize>,
    pub title: String,
    pub url: String,
}

/// The place a tab was at, among those it has been to.
pub fn pos_of(tab: &Value) -> usize {
    (tab["pos"].as_u64().unwrap_or(0) as usize).min(list_of(tab).len().saturating_sub(1))
}

fn told(at: i64, window: Option<usize>, tab: &Value) -> Option<Closed> {
    let url = address_of(list_of(tab).get(pos_of(tab))?)?.to_string();
    Some(Closed { at, window, title: tab["title"].as_str().unwrap_or("").to_string(), url })
}

fn all_of(text: Option<String>) -> Vec<Value> {
    text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// What was closed lately, the oldest first.
pub fn closed(profile: &Path) -> Vec<Closed> {
    let path = profile.join(CLOSED);
    let Some(Value::Array(all)) = read(&path) else { return Vec::new() };
    let mut out: Vec<Closed> = all
        .iter()
        .filter_map(|v| match v["tab"].is_object() {
            true => told(at_of(v), None, &v["tab"]),
            false => {
                let tabs = v["tabs"].as_array()?;
                let shown = tabs.get(v["active"].as_u64().unwrap_or(0) as usize).or(tabs.first())?;
                told(at_of(v), Some(tabs_of(v)), shown)
            }
        })
        .collect();
    out.sort_by_key(|c| c.at);
    out
}

/// Write down something that was closed: a window, or `{"at", "index", "tab"}`. Answers the time that names it.
pub fn put_closed(profile: &Path, mut what: Value) -> i64 {
    let mut named = 0;
    store::keep(profile, CLOSED, |old| {
        let mut all = all_of(old);
        let mut at = at_of(&what);
        while all.iter().any(|v| at_of(v) == at) {
            at += 1;
        }
        named = at;
        what["at"] = json!(at);
        all.push(what);
        for (tab, most) in [(true, MOST_TABS), (false, MOST_WINDOWS)] {
            let mut over = all.iter().filter(|v| v["tab"].is_object() == tab).count().saturating_sub(most);
            all.retain(|v| v["tab"].is_object() != tab || over == 0 || {
                over -= 1;
                false
            });
        }
        Some(Value::Array(all).to_string())
    });
    named
}

/// Take something that was closed out of the list, to open it again.
pub fn take_closed(profile: &Path, at: i64) -> Option<Value> {
    let mut found = None;
    store::keep(profile, CLOSED, |old| {
        let mut all = all_of(old);
        found = Some(all.remove(all.iter().position(|v| at_of(v) == at)?));
        Some(Value::Array(all).to_string())
    });
    found
}

/// Make a closed window one that is to be opened (see `Live::adopt`). Answers its name.
pub fn revive(profile: &Path, at: i64) -> Option<String> {
    let window = take_closed(profile, at).filter(|w| tabs_of(w) > 0)?;
    lay(profile, &window)
}

/// The windows that were open when the browser was last closed, made ones that are to be opened,
/// the last closed first. There are none while another window is open, or if one did not close properly.
pub fn resume(profile: &Path) -> Vec<String> {
    let alone = std::fs::read_dir(profile.join(WINDOWS)).into_iter().flatten().flatten().filter_map(|f| f.file_name().to_str().and_then(|n| n.strip_suffix(".lock")).map(str::to_string)).all(|n| open_lock(&profile.join(WINDOWS), &n).is_some_and(|l| l.try_lock().is_ok()));
    if !alone || !left(profile).is_empty() {
        return Vec::new();
    }
    let mut names = Vec::new();
    store::keep(profile, CLOSED, |old| {
        let mut all = all_of(old);
        let mut from = all.iter().filter(|v| !v["tab"].is_object()).map(at_of).max()?;
        let mut taken: Vec<Value> = Vec::new();
        // Each closed soon after the one before it.
        while let Some(i) = all.iter().enumerate().filter(|(_, v)| !v["tab"].is_object() && at_of(v) >= from - TOGETHER).max_by_key(|(_, v)| at_of(v)).map(|(i, _)| i) {
            from = at_of(&all[i]);
            taken.push(all.remove(i));
        }
        names = taken.iter().filter(|w| tabs_of(w) > 0).filter_map(|w| lay(profile, w)).collect();
        Some(Value::Array(all).to_string())
    });
    names
}

// ---------------------------------------------------------------- forgetting

/// What is to be forgotten of where the user has been.
#[derive(Clone, Debug, PartialEq)]
pub enum Forget {
    /// What was gone to between two times, in seconds.
    Between(i64, i64),
    /// These places, whenever.
    Places(Vec<String>),
}

impl Forget {
    fn covers(&self, place: &Value, otherwise: i64) -> bool {
        match self {
            Forget::Between(from, to) => (*from..=*to).contains(&place["t"].as_i64().filter(|t| *t > 0).unwrap_or(otherwise)),
            Forget::Places(urls) => address_of(place).is_some_and(|u| urls.iter().any(|f| f == u)),
        }
    }

    /// Take what is to be forgotten out of a tab. Answers whether anything is left of it. In a
    /// window that is open (`open`) the page a tab shows stays, as the user can see it.
    fn prune(&self, tab: &mut Value, at: i64, open: bool) -> bool {
        let pos = pos_of(tab);
        let Some(list) = (if tab["list"].is_array() { tab["list"].as_array_mut() } else { tab["urls"].as_array_mut() }) else { return false };
        let goes: Vec<bool> = list.iter().enumerate().map(|(i, p)| !(open && i == pos) && self.covers(p, at)).collect();
        let (mut i, mut j) = (0, 0);
        list.retain(|_| {
            i += 1;
            !goes[i - 1]
        });
        let left = list.len();
        // Where it was, or the nearest before that.
        for g in &goes[..pos.min(goes.len())] {
            j += usize::from(!g);
        }
        if goes.get(pos) == Some(&true) {
            j = j.saturating_sub(1);
            // What it was called was the name of what is gone.
            tab["title"] = json!("");
        }
        tab["pos"] = json!(j.min(left.saturating_sub(1)));
        left > 0
    }

    fn prune_window(&self, w: &mut Value, open: bool) {
        let at = at_of(w) / 1000;
        let mut active = w["active"].as_u64().unwrap_or(0) as usize;
        let Some(tabs) = w["tabs"].as_array_mut() else { return };
        let stays: Vec<bool> = tabs.iter_mut().map(|t| self.prune(t, at, open)).collect();
        let mut i = 0;
        tabs.retain(|_| {
            i += 1;
            stays[i - 1]
        });
        active = stays.iter().take(active).filter(|s| **s).count().min(tabs.len().saturating_sub(1));
        w["active"] = json!(active);
    }
}

/// Forget where the user has been, in the windows too: those that are open are told (see
/// `forgotten`), and what is written down of them and of the rest is changed at once.
pub fn forget(profile: &Path, what: &Forget) {
    if profile.join(CLOSED).exists() {
        store::keep(profile, CLOSED, |old| {
            let mut all = all_of(old);
            all.retain_mut(|v| {
                let at = at_of(v) / 1000;
                match v["tab"].is_object() {
                    true => what.prune(&mut v["tab"], at, false),
                    false => {
                        what.prune_window(v, false);
                        tabs_of(v) > 0
                    }
                }
            });
            Some(Value::Array(all).to_string())
        });
    }
    let dir = profile.join(WINDOWS);
    if !dir.exists() {
        return;
    }
    if let Forget::Between(from, to) = what {
        store::keep(&dir, FORGOTTEN, |old| {
            let mut all: Vec<Value> = all_of(old);
            all.push(json!([now(), from, to]));
            let over = all.len().saturating_sub(20);
            all.drain(..over);
            Some(Value::Array(all).to_string())
        });
    }
    for (name, dead) in files(profile) {
        let json = dir.join(format!("{name}.json"));
        let Some(mut w) = read_window(&json) else { continue };
        what.prune_window(&mut w, !dead);
        // The copy from before goes too: it says what is to be forgotten.
        let _ = std::fs::remove_file(json.with_extension("bak"));
        if tabs_of(&w) == 0 {
            let _ = std::fs::remove_file(&json);
        } else {
            let _ = store::replace(&json, &w.to_string(), None);
        }
    }
    GONE.fetch_add(1, Ordering::Relaxed);
}

/// What any window has had forgotten since a time: from when to when, in seconds.
pub fn forgotten(profile: &Path, since: i64) -> Vec<(i64, i64)> {
    let path = profile.join(WINDOWS).join(FORGOTTEN);
    if !std::fs::metadata(&path).and_then(|m| m.modified()).is_ok_and(|t| t.duration_since(std::time::UNIX_EPOCH).is_ok_and(|d| d.as_millis() as i64 + 2000 > since)) {
        return Vec::new();
    }
    let all = all_of(std::fs::read_to_string(&path).ok());
    all.iter().filter(|f| f[0].as_i64().is_some_and(|at| at >= since)).filter_map(|f| Some((f[1].as_i64()?, f[2].as_i64()?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Temp {
            let dir = std::env::temp_dir().join(format!("swish-session-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(WINDOWS).join(name)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tab(title: &str, urls: &[(&str, i64)]) -> Value {
        json!({ "title": title, "pos": urls.len() - 1, "list": urls.iter().map(|(u, t)| json!({ "u": u, "t": t })).collect::<Vec<_>>() })
    }

    fn window(at: i64, tabs: &[Value]) -> Value {
        json!({ "at": at, "active": tabs.len().saturating_sub(1), "tabs": tabs })
    }

    const T: i64 = 1_700_000_000_000;

    #[test]
    fn a_window_that_did_not_close_is_found_and_taken_once() {
        let t = Temp::new("left");
        let one = window(T, &[tab("A", &[("https://a.test/", 5)])]);
        let mut live = Live::begin(&t.0).unwrap();
        assert!(left(&t.0).is_empty());
        live.write(Some(&one));
        // While its process lives it is nobody else's.
        assert!(left(&t.0).is_empty());
        assert!(Live::adopt(&t.0, &live.name).is_none());
        let name = live.name.clone();
        drop(live);
        assert_eq!(left(&t.0), [Left { name: name.clone(), tabs: 1 }]);
        let (again, was) = Live::adopt(&t.0, &name).unwrap();
        assert_eq!(was, one);
        assert!(Live::adopt(&t.0, &name).is_none() && left(&t.0).is_empty());
        // Closed properly, nothing stays.
        again.end();
        assert!(left(&t.0).is_empty() && Live::adopt(&t.0, &name).is_none());
        assert_eq!(std::fs::read_dir(t.0.join(WINDOWS)).unwrap().count(), 0);
        assert!(Live::adopt(&t.0, "../closed").is_none());
    }

    #[test]
    fn a_damaged_file_falls_back_on_the_one_before() {
        let t = Temp::new("damaged");
        let (one, two) = (window(T, &[tab("A", &[("https://a.test/", 5)])]), window(T + 1, &[tab("B", &[("https://b.test/", 6)])]));
        let mut live = Live::begin(&t.0).unwrap();
        live.write(Some(&one));
        live.write(Some(&two));
        let name = live.name.clone();
        drop(live);
        let json = t.file(&format!("{name}.json"));
        for bad in ["", "{\"tabs\":[{\"list\":[", "\0\0\0\0\0\0", "[1,2]", "{\"tabs\":7}", "{\"tabs\":[{\"list\":[]},3,null]}"] {
            std::fs::write(&json, bad).unwrap();
            let (live, w) = Live::adopt(&t.0, &name).unwrap();
            assert_eq!(w, one, "{bad:?}");
            drop(live);
        }
        // Between the two renames of a write only the copy is there.
        std::fs::remove_file(&json).unwrap();
        assert_eq!(left(&t.0).len(), 1);
        // With neither of any use there is nothing to bring back, and the files go.
        std::fs::write(&json, "nonsense").unwrap();
        std::fs::write(json.with_extension("bak"), "").unwrap();
        assert!(left(&t.0).is_empty() && !json.exists());
        // One that is far too long is not read at all.
        let f = std::fs::File::create(&json).unwrap();
        f.set_len(MOST_FILE + 1).unwrap();
        drop(f);
        assert!(left(&t.0).is_empty() && !json.exists());
        // Nothing to keep: no file.
        let mut live = Live::begin(&t.0).unwrap();
        live.write(Some(&one));
        live.write(None);
        drop(live);
        assert!(left(&t.0).is_empty());
        tidy(&t.0);
        assert!(left(&t.0.join("nowhere")).is_empty() && closed(&t.0.join("nowhere")).is_empty());
    }

    #[test]
    fn what_was_closed_is_listed_and_taken() {
        let t = Temp::new("closed");
        std::fs::write(t.0.join(CLOSED), "not json").unwrap();
        assert!(closed(&t.0).is_empty());
        // As it was kept before: seconds, and addresses alone.
        std::fs::write(t.0.join(CLOSED), r#"[{"at":1700000000,"active":1,"tabs":[{"title":"A","pos":0,"urls":["https://a.test/"]},{"title":"","pos":5,"urls":["https://b.test/","https://c.test/"]}]}]"#).unwrap();
        let a = put_closed(&t.0, json!({ "at": T, "index": 2, "tab": tab("Tab", &[("https://t.test/", 9)]) }));
        assert_eq!(a, T + 1, "two things closed at once have different names");
        let all = closed(&t.0);
        assert_eq!(all, [Closed { at: T, window: Some(2), title: "".into(), url: "https://c.test/".into() }, Closed { at: T + 1, window: None, title: "Tab".into(), url: "https://t.test/".into() }]);
        assert_eq!(take_closed(&t.0, a).unwrap()["index"], 2);
        assert!(take_closed(&t.0, a).is_none() && take_closed(&t.0, 5).is_none());
        let name = revive(&t.0, T).unwrap();
        assert!(closed(&t.0).is_empty() && revive(&t.0, T).is_none());
        assert_eq!(tabs_of(&Live::adopt(&t.0, &name).unwrap().1), 2);
        for i in 0..40 {
            put_closed(&t.0, json!({ "at": T + i * 10, "tab": tab("t", &[("https://t.test/", 9)]) }));
            put_closed(&t.0, window(T + i * 10, &[tab("w", &[("https://w.test/", 9)])]));
        }
        let all = closed(&t.0);
        assert_eq!((all.iter().filter(|c| c.window.is_none()).count(), all.iter().filter(|c| c.window.is_some()).count()), (MOST_TABS, MOST_WINDOWS));
        assert_eq!(all.last().unwrap().at, T + 391);
    }

    #[test]
    fn the_windows_closed_together_last_are_gone_on_with() {
        let t = Temp::new("resume");
        assert!(resume(&t.0).is_empty());
        let w = |at: i64, u: &str| window(at, &[tab(u, &[(u, 5)])]);
        put_closed(&t.0, w(T, "https://old.test/"));
        put_closed(&t.0, w(T + 60_000, "https://one.test/"));
        put_closed(&t.0, w(T + 62_000, "https://two.test/"));
        put_closed(&t.0, json!({ "at": T + 63_000, "tab": tab("t", &[("https://t.test/", 9)]) }));
        // While another window is open there is nothing to go on with.
        let live = Live::begin(&t.0).unwrap();
        assert!(resume(&t.0).is_empty());
        live.end();
        let names = resume(&t.0);
        let of = |n: &String| Live::adopt(&t.0, n).unwrap();
        assert_eq!(names.iter().map(|n| of(n).1["tabs"][0]["title"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["https://two.test/", "https://one.test/"]);
        assert_eq!(closed(&t.0).len(), 2, "the older window and the tab stay in the list");
        // They were not opened: that is for the user to be asked about, and not done by itself again.
        assert!(resume(&t.0).is_empty());
        dismiss(&t.0, &left(&t.0));
        assert!(left(&t.0).is_empty());
        assert_eq!(closed(&t.0).len(), 4);
        // A window with nothing in it that closed last leaves nothing to go on with.
        put_closed(&t.0, window(T + 900_000, &[]));
        assert!(resume(&t.0).is_empty());
        assert_eq!(closed(&t.0).len(), 4);
    }

    #[test]
    fn forgetting_reaches_every_window() {
        let t = Temp::new("forget");
        let s = T / 1000;
        let long = tab("New", &[("https://a.test/", s - 900), ("https://b.test/", s - 10), ("https://c.test/", s - 5)]);
        put_closed(&t.0, json!({ "at": T, "tab": long }));
        put_closed(&t.0, window(T, &[tab("New", &[("https://n.test/", s - 5)]), tab("Old", &[("https://a.test/", s - 900)])]));
        let (mut open, mut dead) = (Live::begin(&t.0).unwrap(), Live::begin(&t.0).unwrap());
        open.write(Some(&window(T, &[long.clone()])));
        dead.write(Some(&window(T, &[long.clone()])));
        let (o, d) = (open.name.clone(), dead.name.clone());
        drop(dead);
        let (before, since) = (gone(), now());
        forget(&t.0, &Forget::Between(s - 60, i64::MAX));
        assert!(gone() > before);
        assert_eq!(forgotten(&t.0, since), [(s - 60, i64::MAX)]);
        assert!(forgotten(&t.0, now() + 10_000).is_empty());
        let addresses = |w: &Value| w["tabs"].as_array().unwrap().iter().map(|t| list_of(t).iter().filter_map(address_of).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("|");
        // The page on show in a window that is open stays; of the rest only what is older does.
        assert_eq!(addresses(&read(&t.file(&format!("{o}.json"))).unwrap()), "https://a.test/ https://c.test/");
        let w = read(&t.file(&format!("{d}.json"))).unwrap();
        assert_eq!((addresses(&w), pos_of(&w["tabs"][0]), w["tabs"][0]["title"].as_str()), ("https://a.test/".into(), 0, Some("")));
        assert_eq!(closed(&t.0).iter().map(|c| (c.window, c.url.as_str())).collect::<Vec<_>>(), [(None, "https://a.test/"), (Some(1), "https://a.test/")]);
        forget(&t.0, &Forget::Places(vec!["https://a.test/".into()]));
        assert!(closed(&t.0).is_empty() && left(&t.0).is_empty());
        open.end();
    }

    #[test]
    fn two_at_once_do_not_spoil_the_list() {
        let t = Temp::new("both");
        std::thread::scope(|s| {
            for k in 0..4 {
                let dir = &t.0;
                s.spawn(move || {
                    for i in 0..5 {
                        put_closed(dir, json!({ "at": T + i, "tab": tab(&format!("{k}"), &[("https://t.test/", 9)]) }));
                    }
                });
            }
        });
        let all = closed(&t.0);
        assert_eq!(all.len(), 20);
        assert!(all.windows(2).all(|w| w[0].at < w[1].at));
    }
}
