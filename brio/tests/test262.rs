//! Runs test262, the tests of the language's own standard, in each way that Brio can run code: by the
//! interpreter, with functions compiled as they get hot, and with everything compiled at once.
//! Which tests pass must not depend on that.
//!
//!   git clone --depth 1 https://github.com/tc39/test262
//!   TEST262=path/to/test262 cargo test --release -p brio --test test262 -- --nocapture
//!
//! `TEST262_ONLY` picks the tests with that in their path, `TEST262_OUT` names a file for the list of
//! those that failed. Without TEST262 there is nothing to do.

use brio::jit::Mode;
use brio::realm::Realm;
use brio::value::*;
use brio::vm::{Host, Vm};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[global_allocator]
static POOL: brio::pool::Pool = brio::pool::Pool;

struct Files;

impl Host for Files {
    fn resolve(&mut self, name: &str, from: &str, _: Gc<Realm>) -> Result<String, String> {
        match Path::new(from).parent().unwrap_or(Path::new("")).join(name).canonicalize() {
            Ok(path) if path.is_file() => Ok(path.to_string_lossy().into_owned()),
            _ => Err(format!("Cannot find module '{name}'")),
        }
    }
    fn load(&mut self, full: &str) -> Result<(String, Vec<u16>), String> {
        let text = std::fs::read(full).map_err(|e| e.to_string())?;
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
    let text = String::from_utf8_lossy(&std::fs::read(&path).ok()?).into_owned();
    let meta = text.split("/*---").nth(1)?.split("---*/").next()?.replace('\r', "");
    let negative = meta.find("\nnegative:").map(|i| {
        let part = &meta[i..];
        let get = |k: &str| part.lines().find_map(|l| l.trim().strip_prefix(k)).unwrap_or("").trim().to_string();
        (get("phase:"), get("type:"))
    });
    Some(Test { flags: list(&meta, "flags"), includes: list(&meta, "includes"), negative, text, path })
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
            let text = std::fs::read_to_string(harness.join(&f)).map_err(|e| format!("{f}: {e}"))?;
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
    let mut l: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    l.sort();
    for p in l {
        let s = p.to_string_lossy().replace('\\', "/");
        if p.is_dir() {
            // Other proposals, and what is not part of the engine: `Intl`.
            if !s.ends_with("/intl402") && !s.ends_with("/staging") {
                all(&p, only, out);
            }
        } else if s.ends_with(".js") && !s.contains("_FIXTURE") && s.contains(only) {
            out.push(p);
        }
    }
}

const MODES: [(Mode, &str); 3] = [(Mode::Off, "interpreter"), (Mode::On, "compiler"), (Mode::Always, "everything compiled")];

#[test]
fn the_standard() {
    let Some(root) = std::env::var_os("TEST262").map(PathBuf::from) else { return };
    let mut files = Vec::new();
    all(&root.join("test"), &std::env::var("TEST262_ONLY").unwrap_or_default(), &mut files);
    assert!(!files.is_empty(), "no tests in {}", root.display());
    let (files, harness) = (std::sync::Arc::new(files), root.join("harness"));
    let at = std::sync::Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = (0..std::thread::available_parallelism().map_or(2, |n| n.get()))
        .map(|_| {
            let (files, harness, at) = (files.clone(), harness.clone(), at.clone());
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(move || {
                    let mut out = Vec::new();
                    loop {
                        let i = at.fetch_add(1, Ordering::Relaxed);
                        let Some(f) = files.get(i) else { return out };
                        let Some(t) = read(f.clone()) else { continue };
                        let has = |f: &str| t.flags.iter().any(|x| x == f);
                        // Agents that wait for each other need threads, which the engine leaves to others.
                        if t.text.contains("$262.agent") {
                            continue;
                        }
                        for strict in [false, true] {
                            if if strict { has("noStrict") || has("raw") || has("module") } else { has("onlyStrict") } {
                                continue;
                            }
                            out.push((i, strict, MODES.map(|m| run(&t, &harness, strict, m.0).err())));
                        }
                    }
                })
                .unwrap()
        })
        .collect();
    let mut results: Vec<_> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
    results.sort_by_key(|r| (r.0, r.1));
    let mut differ = Vec::new();
    let mut failed = String::new();
    for (i, strict, r) in &results {
        let name = format!("{}{}", files[*i].strip_prefix(&root).unwrap_or(&files[*i]).display(), if *strict { " (strict)" } else { "" });
        if r.iter().any(|x| x.is_some() != r[0].is_some()) {
            differ.push(format!("{name}: {r:?}"));
        }
        if let Some(e) = &r[0] {
            failed += &format!("{name}: {}\n", e.lines().next().unwrap_or(""));
        }
    }
    for (n, m) in MODES.iter().enumerate() {
        println!("{}: {} of {} pass", m.1, results.iter().filter(|r| r.2[n].is_none()).count(), results.len());
    }
    if let Some(f) = std::env::var_os("TEST262_OUT") {
        std::fs::write(f, failed).unwrap();
    }
    assert!(differ.is_empty(), "{} differ:\n{}", differ.len(), differ.join("\n"));
}
