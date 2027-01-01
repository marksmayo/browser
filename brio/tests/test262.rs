//! Runs test262, the tests of the language's own standard, in each way that Brio can run code: by the
//! interpreter, with functions compiled as they get hot, and with everything compiled at once.
//! Which tests pass must not depend on that.
//!
//!   git clone --depth 1 https://github.com/tc39/test262
//!   TEST262=path/to/test262 cargo test --release -p brio --test test262 -- --nocapture
//!
//! `TEST262` may also be a bare store of git's that has the tests (`conformance/test262.py` keeps one in the
//! temporary folder): they are then read out of its `FETCH_HEAD`, as some 50,000 files take long to write.
//!
//! `TEST262_ONLY` picks the tests with that in their path, `TEST262_OUT` names a file for the list of
//! those that failed, `TEST262_JOBS` says how many processes run at a time. Without TEST262 there is
//! nothing to do.

use brio::jit::Mode;
use brio::realm::Realm;
use brio::value::*;
use brio::vm::{Host, Vm};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Memory with a limit: some tests want more than a machine has, and what runs next to them needs some.
struct Limited;

static USED: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(usize::MAX);

impl Limited {
    /// Is there room for so much more?
    fn take(&self, n: usize) -> bool {
        let fits = USED.fetch_add(n, Ordering::Relaxed).saturating_add(n) <= MOST.load(Ordering::Relaxed);
        if !fits {
            USED.fetch_sub(n, Ordering::Relaxed);
        }
        fits
    }
}

// SAFETY: everything is passed on to the allocator that the engine has elsewhere too.
unsafe impl std::alloc::GlobalAlloc for Limited {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        if self.take(l.size()) { unsafe { brio::pool::Pool.alloc(l) } } else { std::ptr::null_mut() }
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        if self.take(l.size()) { unsafe { brio::pool::Pool.alloc_zeroed(l) } } else { std::ptr::null_mut() }
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, n: usize) -> *mut u8 {
        if !self.take(n) {
            return std::ptr::null_mut();
        }
        USED.fetch_sub(l.size(), Ordering::Relaxed);
        unsafe { brio::pool::Pool.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        USED.fetch_sub(l.size(), Ordering::Relaxed);
        unsafe { brio::pool::Pool.dealloc(p, l) }
    }
}

#[global_allocator]
static MEMORY: Limited = Limited;

/// Is this a bare store of git's?
fn is_store(root: &Path) -> bool {
    root.join("FETCH_HEAD").is_file()
}

/// Where the tests are.
fn root() -> PathBuf {
    std::env::var_os("TEST262").unwrap_or_default().into()
}

/// The running `git` that gives the files of a store.
struct Store(std::process::Child, std::io::BufReader<std::process::ChildStdout>);

impl Store {
    fn open() -> Store {
        let (one, two) = (std::process::Stdio::piped, std::process::Stdio::piped);
        let mut c = std::process::Command::new("git").arg("-C").arg(root()).args(["cat-file", "--batch"]).stdin(one()).stdout(two()).spawn().unwrap();
        let out = std::io::BufReader::new(c.stdout.take().unwrap());
        Store(c, out)
    }
    fn file(&mut self, name: &str) -> std::io::Result<Vec<u8>> {
        use std::io::{BufRead, Read, Write};
        writeln!(self.0.stdin.as_mut().unwrap(), "FETCH_HEAD:{name}")?;
        let mut head = String::new();
        self.1.read_line(&mut head)?;
        let Some(n) = head.split(" blob ").nth(1).and_then(|n| n.trim().parse::<usize>().ok()) else { return Err(std::io::ErrorKind::NotFound.into()) };
        let mut text = vec![0; n + 1];
        self.1.read_exact(&mut text)?;
        text.pop();
        Ok(text)
    }
}

/// What is in a file of the tests, wherever they are.
fn contents(path: &Path) -> std::io::Result<Vec<u8>> {
    thread_local!(static STORE: RefCell<Option<Store>> = RefCell::default());
    let Ok(name) = path.strip_prefix(root()) else { return std::fs::read(path) };
    if !is_store(&root()) {
        return std::fs::read(path);
    }
    let name = name.to_string_lossy().replace('\\', "/");
    STORE.with_borrow_mut(|s| s.get_or_insert_with(Store::open).file(&name))
}

struct Files;

impl Host for Files {
    fn resolve(&mut self, name: &str, from: &str, _: Gc<Realm>) -> Result<String, String> {
        if is_store(&root()) {
            let mut path = Path::new(from).parent().unwrap_or(Path::new("")).to_path_buf();
            for part in name.split('/').filter(|p| *p != ".") {
                if part == ".." { path.pop(); } else { path.push(part); }
            }
            return contents(&path).map(|_| path.to_string_lossy().into_owned()).map_err(|_| format!("Cannot find module '{name}'"));
        }
        match Path::new(from).parent().unwrap_or(Path::new("")).join(name).canonicalize() {
            Ok(path) if path.is_file() => Ok(path.to_string_lossy().into_owned()),
            _ => Err(format!("Cannot find module '{name}'")),
        }
    }
    fn load(&mut self, full: &str) -> Result<(String, Vec<u16>), String> {
        let text = contents(Path::new(full)).map_err(|e| e.to_string())?;
        Ok((full.to_string(), String::from_utf8_lossy(&text).encode_utf16().collect()))
    }
}

/// `$262`, for a world of its own.
fn host_object(vm: &mut Vm, realm: Gc<Realm>) -> Gc<Obj> {
    let o = vm.object();
    vm.put_name(o, "global", Value::obj(realm.global), ALL);
    vm.methods_on(
        o,
        &[
            ("createRealm", 0, |vm, _, _| {
                let r = vm.new_realm();
                Ok(Value::obj(host_object(vm, r)))
            }),
            ("gc", 0, |vm, _, _| {
                vm.collect();
                Ok(UNDEFINED)
            }),
            ("detachArrayBuffer", 1, |_, _, args| {
                if let Some(b) = args.get(0).to_obj().and_then(|o| o.buffer()) {
                    b.bytes = Vec::new();
                    b.detached = true;
                }
                Ok(NULL)
            }),
        ],
    );
    let eval = vm.host_function(
        "evalScript",
        1,
        Rc::new(move |vm, _, args| {
            let s = vm.to_str(args.get(0))?.chars().units();
            let was = std::mem::replace(&mut vm.realm, realm);
            let r = vm.eval_units(s, "evalScript");
            vm.realm = was;
            r
        }),
    );
    vm.put_name(o, "evalScript", Value::obj(eval), HIDDEN);
    o
}

struct Test {
    path: PathBuf,
    text: String,
    flags: Vec<String>,
    includes: Vec<String>,
    /// The phase and the kind of the error it is to end with.
    negative: Option<(String, String)>,
}

fn list(meta: &str, name: &str) -> Vec<String> {
    let Some(at) = meta.find(&format!("\n{name}:")) else { return Vec::new() };
    let rest = &meta[at + name.len() + 2..];
    let first = rest.lines().next().unwrap_or("").trim();
    let clean = |s: &str| s.trim().trim_matches(['"', '\'']).to_string();
    if let Some(l) = first.strip_prefix('[') {
        let l = if l.contains(']') { l.to_string() } else { rest[rest.find('[').unwrap() + 1..].to_string() };
        return l.split(']').next().unwrap_or("").split(',').map(clean).filter(|s| !s.is_empty()).collect();
    }
    rest.lines().skip(1).map_while(|l| l.trim().strip_prefix("- ").map(clean)).collect()
}

fn read(path: PathBuf) -> Option<Test> {
    let text = String::from_utf8_lossy(&contents(&path).ok()?).into_owned();
    let meta = text.split("/*---").nth(1)?.split("---*/").next()?.replace('\r', "");
    let negative = meta.find("\nnegative:").map(|i| {
        let part = &meta[i..];
        let get = |k: &str| part.lines().find_map(|l| l.trim().strip_prefix(k)).unwrap_or("").trim().to_string();
        (get("phase:"), get("type:"))
    });
    Some(Test { flags: list(&meta, "flags"), includes: list(&meta, "includes"), negative, text, path })
}

/// A file that many tests want, which is read once.
fn helper(path: &Path) -> std::io::Result<Rc<str>> {
    thread_local!(static READ: RefCell<std::collections::HashMap<PathBuf, Rc<str>>> = RefCell::default());
    if let Some(t) = READ.with_borrow(|r| r.get(path).cloned()) {
        return Ok(t);
    }
    let text: Rc<str> = String::from_utf8_lossy(&contents(path)?).into();
    READ.with_borrow_mut(|r| r.insert(path.to_path_buf(), text.clone()));
    Ok(text)
}

/// Run one test in one way; what is wrong, if anything.
fn run(t: &Test, harness: &Path, strict: bool, mode: Mode) -> Result<(), String> {
    let has = |f: &str| t.flags.iter().any(|x| x == f);
    let mut vm = Vm::new();
    vm.set_jit(mode);
    vm.host = Box::new(Files);
    let said = Rc::new(RefCell::new(String::new()));
    let out = said.clone();
    let print = vm.host_function(
        "print",
        1,
        Rc::new(move |vm, _, args| {
            let line = vm.describe(args.get(0));
            out.borrow_mut().push_str(&(line + "\n"));
            Ok(UNDEFINED)
        }),
    );
    let realm = vm.realm;
    vm.put_name(realm.global, "print", Value::obj(print), HIDDEN);
    let o = host_object(&mut vm, realm);
    vm.put_name(realm.global, "$262", Value::obj(o), HIDDEN);
    let begun = std::time::Instant::now();
    vm.interrupt = Some(Box::new(move || begun.elapsed().as_secs() < 30));
    if !has("raw") {
        let mut files = vec!["assert.js".to_string(), "sta.js".to_string()];
        if has("async") {
            files.push("doneprintHandle.js".into());
        }
        files.extend(t.includes.iter().cloned());
        for f in files {
            let text = helper(&harness.join(&f)).map_err(|e| format!("{f}: {e}"))?;
            if let Err(e) = vm.eval(&text, &f) {
                return Err(format!("{f}: {}", vm.describe(e)));
            }
        }
    }
    let name = t.path.to_string_lossy().into_owned();
    let text = if strict { format!("\"use strict\";\n{}", t.text) } else { t.text.clone() };
    let r = if has("module") { vm.eval_module(&text, &name) } else { vm.eval(&text, &name) };
    vm.run_jobs();
    let lost = std::mem::take(&mut vm.uncaught).into_iter().map(|u| u.1).next();
    let failed = r.err().or(if has("module") { lost } else { None });
    let kind = match failed {
        Some(e) => Some(vm.describe(e)),
        None => None,
    };
    match (&t.negative, kind) {
        (Some((_, want)), Some(got)) if got.starts_with(want.as_str()) => Ok(()),
        (Some((_, want)), got) => Err(format!("wanted {want}, not {got:?}")),
        (None, Some(e)) => Err(e),
        (None, None) if has("async") => {
            let s = said.borrow();
            if s.contains("Test262:AsyncTestComplete") { Ok(()) } else { Err(format!("not done: {s}")) }
        }
        _ => Ok(()),
    }
}

fn all(dir: &Path, only: &str, out: &mut Vec<PathBuf>) {
    let list = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut l: Vec<_> = list.map(|e| (e.path(), e.file_type().is_ok_and(|t| t.is_dir()))).collect();
    l.sort();
    for (p, folder) in l {
        let s = p.to_string_lossy().replace('\\', "/");
        if folder {
            // Other proposals, and what is not part of the engine: `Intl`. Its tests run if asked for by name.
            if (!s.ends_with("/intl402") || only.contains("intl402")) && !s.ends_with("/staging") {
                all(&p, only, out);
            }
        } else if s.ends_with(".js") && !s.contains("_FIXTURE") && s.contains(only) {
            out.push(p);
        }
    }
}

const MODES: [(Mode, &str); 3] = [(Mode::Off, "interpreter"), (Mode::On, "compiler"), (Mode::Always, "everything compiled")];
/// How many tests one process runs before the next takes over.
const PART: usize = 200;

/// The part of a process that runs tests: those in the files that it reads the numbers and names of. It
/// says what it begins and how that ended, so that it is known what it was at if it dies.
fn work(harness: &Path) {
    for l in std::io::stdin().lines().map_while(|l| l.ok()) {
        // The number of the file, what of it was done before a process died, and its name.
        let mut w = l.splitn(3, ' ');
        let (Some(i), Some(done), Some(file)) = (w.next(), w.next().and_then(|n| n.parse::<usize>().ok()), w.next()) else { continue };
        let Some(t) = read(file.into()) else { continue };
        let has = |f: &str| t.flags.iter().any(|x| x == f);
        // Agents that wait for each other need threads, which the engine leaves to others.
        if t.text.contains("$262.agent") {
            continue;
        }
        for strict in [false, true] {
            if if strict { has("noStrict") || has("raw") || has("module") } else { has("onlyStrict") } {
                continue;
            }
            for (n, m) in MODES.iter().enumerate() {
                if (strict as usize) * MODES.len() + n < done {
                    continue;
                }
                println!("\n@ {i} {} {n}", strict as u8);
                match run(&t, harness, strict, m.0) {
                    Ok(()) => println!("\n= ok"),
                    Err(e) => println!("\n= {}", e.lines().next().unwrap_or("?")),
                }
            }
        }
    }
}

/// What came of a test in one way: nothing, or what went wrong.
type Ends = std::collections::BTreeMap<(usize, bool, usize), Option<String>>;

/// Have other processes do these, however often they die.
fn hand_out(files: &[PathBuf], mut part: Vec<usize>, out: &mut Ends) {
    use std::io::Write;
    let mut done = 0;
    let me = std::env::current_exe().unwrap();
    while !part.is_empty() {
        let mut child = std::process::Command::new(&me)
            .args(["the_standard", "--exact", "--nocapture"])
            .env("TEST262_WORK", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let numbers: String = part.iter().enumerate().map(|(n, &i)| format!("{i} {} {}\n", if n == 0 { done } else { 0 }, files[i].display())).collect();
        // It has died already if this fails, which shows below.
        let _ = child.stdin.take().unwrap().write_all(numbers.as_bytes());
        let said = child.wait_with_output().unwrap();
        let mut at = None;
        for l in String::from_utf8_lossy(&said.stdout).lines() {
            if let Some(w) = l.strip_prefix("@ ") {
                let n: Vec<usize> = w.split(' ').filter_map(|x| x.parse().ok()).collect();
                at = Some((n[0], n[1] == 1, n[2]));
            } else if let (Some(w), Some(k)) = (l.strip_prefix("= "), at) {
                out.insert(k, (w != "ok").then(|| w.to_string()));
                at = None;
            }
        }
        if said.status.success() {
            return;
        }
        // The next goes on after that one.
        let Some(k) = at else { panic!("a process that runs tests did not start: {}", said.status) };
        out.insert(k, Some(format!("the program ended: {}", said.status)));
        part.drain(..part.iter().position(|&i| i == k.0).unwrap());
        done = k.1 as usize * MODES.len() + k.2 + 1;
    }
}

#[test]
fn the_standard() {
    let Some(root) = std::env::var_os("TEST262").map(PathBuf::from) else { return };
    let harness = root.join("harness");
    if std::env::var_os("TEST262_WORK").is_some() {
        MOST.store(1 << 30, Ordering::Relaxed);
        let run = move || work(&harness);
        std::thread::Builder::new().stack_size(64 << 20).spawn(run).unwrap().join().unwrap();
        return;
    }
    let mut files = Vec::new();
    let only = std::env::var("TEST262_ONLY").unwrap_or_default();
    if is_store(&root) {
        let list = std::process::Command::new("git").arg("-C").arg(&root).args(["ls-tree", "-r", "--name-only", "FETCH_HEAD"]).output().unwrap().stdout;
        let other = [if only.contains("intl402") { "/staging/" } else { "/intl402/" }, "/staging/", "_FIXTURE"];
        let wanted = |l: &&str| l.starts_with("test/") && l.ends_with(".js") && l.contains(&only) && !other.iter().any(|o| l.contains(o));
        files.extend(String::from_utf8_lossy(&list).lines().filter(wanted).map(|l| root.join(l)));
    } else {
        all(&root.join("test"), &only, &mut files);
    }
    assert!(!files.is_empty(), "no tests in {}", root.display());
    let many = std::env::var("TEST262_JOBS").ok().and_then(|n| n.parse().ok());
    let many = many.unwrap_or(std::thread::available_parallelism().map_or(2, |n| n.get()));
    let at = AtomicUsize::new(0);
    let results: Ends = std::thread::scope(|s| {
        let work = || {
            let mut out = Ends::new();
            loop {
                let i = at.fetch_add(PART, Ordering::Relaxed);
                if i >= files.len() {
                    return out;
                }
                eprintln!("{i} of {} files", files.len());
                hand_out(&files, (i..(i + PART).min(files.len())).collect(), &mut out);
            }
        };
        let threads: Vec<_> = (0..many).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let (mut differ, mut failed) = (Vec::new(), String::new());
    let mut tests: Vec<_> = results.keys().map(|k| (k.0, k.1)).collect();
    tests.dedup();
    for &(i, strict) in &tests {
        let name = format!("{}{}", files[i].strip_prefix(&root).unwrap_or(&files[i]).display(), if strict { " (strict)" } else { "" });
        let r = [0, 1, 2].map(|n| results.get(&(i, strict, n)));
        if r.iter().any(|x| x.map(|x| x.is_some()) != r[0].map(|x| x.is_some())) {
            differ.push(format!("{name}: {r:?}"));
        }
        if let Some(Some(e)) = r[0] {
            failed += &format!("{name}: {e}\n");
        }
    }
    for (n, m) in MODES.iter().enumerate() {
        println!("{}: {} of {} pass", m.1, results.iter().filter(|r| r.0.2 == n && r.1.is_none()).count(), tests.len());
    }
    if let Some(f) = std::env::var_os("TEST262_OUT") {
        std::fs::write(f, failed).unwrap();
    }
    assert!(differ.is_empty(), "{} differ:\n{}", differ.len(), differ.join("\n"));
}
