//! The extensions in hand: those installed in the profile, and those of this run only.
//!
//! An installed one is a file or folder in `extensions`, named by its id. What the user said of
//! them (which are off) and where each came from is in `extensions.json` beside it; one that the
//! file says nothing of, as in a profile from before there was such a file, is on. The file changes
//! whenever the set does, so a browser that runs already sees what another did by looking at it.

use super::{data_dir, private, Extension, Package};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MARKS: &str = "extensions.json";

#[derive(Clone)]
pub struct Held {
    pub ext: Arc<Extension>,
    pub on: bool,
    /// Installed in the profile, and not for this run only.
    pub kept: bool,
    /// Where the user took it from, if that is known.
    pub from: String,
    /// Which of the installations of this profile put it there.
    at: u64,
    /// What it is in the profile.
    file: PathBuf,
}

type Sign = Option<(u64, std::time::SystemTime)>;

#[derive(Default)]
struct Set {
    all: Vec<Held>,
    /// What is in the folder and cannot be loaded: its name there, and why.
    broken: Vec<(String, String)>,
    /// The file of marks as it was when last looked at, once the installed ones have been loaded.
    seen: Option<Sign>,
}

#[cfg(not(test))]
fn with<R>(f: impl FnOnce(&mut Set) -> R) -> R {
    static SET: Mutex<Option<Set>> = Mutex::new(None);
    f(SET.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// Each test has a set of its own, as it has a profile of its own.
#[cfg(test)]
fn with<R>(f: impl FnOnce(&mut Set) -> R) -> R {
    thread_local!(static SET: std::cell::RefCell<Set> = std::cell::RefCell::default());
    SET.with(|s| f(&mut s.borrow_mut()))
}

/// The profile folder; in a test never that of whoever runs it.
fn home() -> Option<PathBuf> {
    #[cfg(test)]
    return Some(crate::places::test_dir());
    #[cfg(not(test))]
    super::profile_dir()
}

fn sign() -> Sign {
    let m = std::fs::metadata(home()?.join(MARKS)).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn marks() -> Value {
    home().and_then(|h| std::fs::read_to_string(h.join(MARKS)).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
}

/// Change what is written down of the installed ones: `f` is given all of it, by id, and the
/// number of this change.
fn mark(f: impl FnOnce(&mut serde_json::Map<String, Value>, u64)) -> Result<(), String> {
    let home = home().ok_or("no profile folder")?;
    let done = crate::places::store::keep(&home, MARKS, |old| {
        let mut v: Value = old.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        let n = v["changes"].as_u64().unwrap_or(0) + 1;
        let mut list = v["extensions"].as_object_mut().map(std::mem::take).unwrap_or_default();
        f(&mut list, n);
        Some(json!({ "changes": n, "extensions": list }).to_string())
    });
    done.map(|_| ()).ok_or_else(|| format!("{} cannot be written", home.join(MARKS).display()))
}

/// What a folder holds under a name. The names are those the folder gives, so that nothing outside
/// it is ever meant; some systems do not tell capitals apart, so neither does this.
fn named(dir: &Path, name: &str) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name)).map(|e| e.path()).collect()
}

fn delete(path: &Path) -> Result<(), String> {
    let gone = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    gone.map_err(|e| format!("{}: {e}", path.display()))
}

/// Make an extension active for this run. A later one with the same id replaces the earlier.
pub fn add(ext: Extension) -> Arc<Extension> {
    let ext = Arc::new(ext);
    let from = ext.source.display().to_string();
    with(|s| {
        s.all.retain(|h| !h.ext.id.eq_ignore_ascii_case(&ext.id));
        s.all.push(Held { ext: ext.clone(), on: true, kept: false, from, at: 0, file: PathBuf::new() });
    });
    ext
}

/// Every extension in hand, those that are off too.
pub fn all() -> Vec<Held> {
    with(|s| s.all.clone())
}

pub fn broken() -> Vec<(String, String)> {
    with(|s| s.broken.clone())
}

pub fn on() -> Vec<Arc<Extension>> {
    with(|s| s.all.iter().filter(|h| h.on).map(|h| h.ext.clone()).collect())
}

/// Load every installed extension. Does nothing, and creates nothing, when none is installed.
pub fn load_installed() {
    with(read);
}

/// Take in what another window or a command changed since. This is asked before every page, and
/// costs one look at a file.
pub fn refresh() {
    with(|s| {
        if s.seen.is_some_and(|seen| seen != sign()) {
            read(s);
        }
    });
}

fn read(s: &mut Set) {
    s.seen = Some(sign());
    s.broken.clear();
    let marks = marks();
    let old = std::mem::take(&mut s.all);
    let dir = home().map(|p| p.join("extensions"));
    let mut paths: Vec<PathBuf> = dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).collect();
    paths.sort();
    let at = |id: &str| marks["extensions"][id]["at"].as_u64().unwrap_or(0);
    for file in paths {
        // One that is in hand already, and was not put there again, is not read again.
        let ext = match old.iter().find(|h| h.kept && h.file == file && h.at == at(&h.ext.id)) {
            Some(h) => h.ext.clone(),
            None => match Extension::load(&file) {
                Ok(e) => Arc::new(e),
                Err(e) => {
                    eprintln!("extension {}: {e}", file.display());
                    s.broken.push((file.file_name().unwrap_or_default().to_string_lossy().into_owned(), e));
                    continue;
                }
            },
        };
        let said = &marks["extensions"][&ext.id];
        s.all.retain(|h| h.ext.id != ext.id);
        s.all.push(Held { on: said["off"] != json!(true), kept: true, from: said["from"].as_str().unwrap_or("").to_string(), at: at(&ext.id), file, ext });
    }
    // Those of this run only come after, and go before an installed one of the same id.
    for h in old.into_iter().filter(|h| !h.kept) {
        s.all.retain(|k| !k.ext.id.eq_ignore_ascii_case(&h.ext.id));
        s.all.push(h);
    }
}

/// Turn an extension on or off, from the next page on.
pub fn switch(id: &str, on: bool) -> Result<(), String> {
    refresh();
    let kept = with(|s| {
        let h = s.all.iter_mut().find(|h| h.ext.id == id)?;
        if !h.kept {
            h.on = on;
        }
        Some(h.kept)
    });
    if !kept.ok_or("that extension is not installed")? {
        return Ok(());
    }
    mark(|list, _| {
        if !list.get(id).is_some_and(Value::is_object) {
            list.insert(id.to_string(), json!({}));
        }
        list[id]["off"] = json!(!on);
    })?;
    with(|s| s.seen.is_some().then(|| read(s)));
    Ok(())
}

/// Put a package into the profile, so that it loads on every start. One of the same id makes way
/// for it, and what that stored is there for the new one, as when an extension is brought up to date.
pub fn place(package: &Package) -> Result<Arc<Extension>, String> {
    let (home, ext) = (home().ok_or("no profile folder")?, &package.ext);
    let dir = home.join("extensions");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // It is written out beside the folder first: no other window finds half of it there.
    let new = home.join(format!("extension-new-{}", std::process::id()));
    if new.exists() {
        delete(&new)?;
    }
    let written = match &package.raw {
        Some(bytes) => std::fs::write(&new, bytes),
        None => ext.files.iter().try_for_each(|(name, bytes)| {
            let to = new.join(name);
            std::fs::create_dir_all(to.parent().unwrap_or(&new))?;
            std::fs::write(to, bytes)
        }),
    };
    let dest = dir.join(&ext.id);
    let placed = written.map_err(|e| e.to_string()).and_then(|_| {
        files_of(&dir, &ext.id).iter().try_for_each(|p| delete(p))?;
        // Something that looks at every new file, as a virus scanner does, may hold it for a moment.
        let mut tries = 0;
        loop {
            match std::fs::rename(&new, &dest) {
                Err(_) if tries < 20 => tries += 1,
                done => break done.map_err(|e| e.to_string()),
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });
    if placed.is_err() {
        let _ = delete(&new);
    }
    let from = std::path::absolute(&ext.source).unwrap_or_else(|_| ext.source.clone()).display().to_string();
    let marked = mark(|list, n| {
        list.retain(|k, _| !k.eq_ignore_ascii_case(&ext.id));
        if placed.is_ok() {
            list.insert(ext.id.clone(), json!({ "from": from, "at": n }));
        }
    });
    with(|s| {
        if placed.is_ok() {
            // One of this run only would stand before it.
            s.all.retain(|h| h.kept || !h.ext.id.eq_ignore_ascii_case(&ext.id));
        }
        s.seen.is_some().then(|| read(s));
    });
    placed.and(marked)?;
    Extension::load(&dest).map(Arc::new)
}

/// What an extension is in the folder: what is named by its id, or what it was loaded from there.
fn files_of(dir: &Path, id: &str) -> Vec<PathBuf> {
    let mut files = named(dir, id);
    for h in all() {
        if h.kept && h.ext.id.eq_ignore_ascii_case(id) && !files.contains(&h.file) && h.file.exists() {
            files.push(h.file);
        }
    }
    files
}

/// Copy a package into the profile so it loads on every start. Returns the installed extension.
pub fn install(path: &Path) -> Result<Arc<Extension>, String> {
    place(&Package::read(path)?)
}

/// Remove an installed extension and its stored data. Returns whether it was installed.
pub fn remove(id: &str) -> Result<bool, String> {
    let Some(home) = home() else { return Ok(false) };
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err("not an extension id".to_string());
    }
    // One of this run only goes from the run, and leaves what is installed under its id alone.
    let run_only = with(|s| {
        let before = s.all.len();
        s.all.retain(|h| h.kept || h.ext.id != id);
        s.all.len() < before
    });
    let files = files_of(&home.join("extensions"), id);
    if !(run_only && !files.is_empty()) {
        for f in &files {
            delete(f)?;
        }
        for f in named(&home.join("extension-data"), &format!("{id}.json")) {
            delete(&f)?;
        }
        if let Ok(mut all) = UNWRITTEN.lock() {
            all.retain(|e| !e.0.eq_ignore_ascii_case(id));
        }
        if !files.is_empty() {
            mark(|list, _| list.retain(|k, _| !k.eq_ignore_ascii_case(id)))?;
        }
    }
    with(|s| s.seen.is_some().then(|| read(s)));
    Ok(run_only || !files.is_empty())
}

// ---------------------------------------------------------------- what they store

/// Only what is in hand has anything stored: a page that is still open with the scripts of one
/// that was removed writes nothing down again.
fn data_file(id: &str) -> Option<PathBuf> {
    if !with(|s| s.all.iter().any(|h| h.ext.id == id)) {
        return None;
    }
    #[cfg(test)]
    let dir = data_dir().and(home());
    #[cfg(not(test))]
    let dir = data_dir();
    dir.map(|p| p.join("extension-data").join(format!("{id}.json")))
}

/// What extensions stored in a private session: kept for as long as it runs, and never written down.
static UNWRITTEN: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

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
        if let (Ok(mut all), true) = (UNWRITTEN.lock(), with(|s| s.all.iter().any(|h| h.ext.id == id))) {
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
