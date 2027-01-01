//! Runs the scripts in `js`, and the conformance tests of the engines zoo when they are there
//! (`python zoo/run.py` fetches them).

use brio::realm::Realm;
use brio::value::*;
use brio::vm::{Host, Vm};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

struct Files;

impl Host for Files {
    fn resolve(&mut self, name: &str, from: &str, _: Gc<Realm>) -> Result<String, String> {
        // One name for a file however it was come by, so that it is one module.
        let path = Path::new(from).parent().unwrap_or(Path::new("")).join(name);
        match path.canonicalize() {
            Ok(path) if path.is_file() => Ok(path.to_string_lossy().into_owned()),
            _ => Err(format!("Cannot find module '{name}'")),
        }
    }
    fn load(&mut self, full: &str) -> Result<(String, Vec<u16>), String> {
        let text = std::fs::read_to_string(full).map_err(|e| e.to_string())?;
        Ok((full.to_string(), text.encode_utf16().collect()))
    }
}

/// Run files one after the other, and then whatever they left to do. Gives what they printed.
fn run(files: &[PathBuf], after: &str) -> Result<String, String> {
    let mut vm = Vm::new();
    vm.host = Box::new(Files);
    let said = Rc::new(RefCell::new(String::new()));
    let out = said.clone();
    let print = vm.host_function(
        "log",
        1,
        Rc::new(move |vm, _, args| {
            let line = vm.describe(args.get(0));
            out.borrow_mut().push_str(&(line + "\n"));
            Ok(UNDEFINED)
        }),
    );
    let global = vm.realm.global;
    let console = vm.object();
    vm.put_name(console, "log", Value::obj(print), HIDDEN);
    vm.put_name(global, "console", Value::obj(console), HIDDEN);
    vm.put_name(global, "print", Value::obj(print), HIDDEN);
    vm.interrupt = Some(Box::new({
        let begun = std::time::Instant::now();
        move || begun.elapsed().as_secs() < 60
    }));
    let mut step = |text: &str, name: &str| {
        let r = vm.eval(text, name);
        vm.run_jobs();
        // Promises may be rejected with nobody listening.
        let lost = std::mem::take(&mut vm.uncaught).into_iter().find(|u| u.0.is_undef()).map(|u| u.1);
        match r.err().or(lost) {
            Some(e) => Err(format!("{name}: {}", vm.describe(e))),
            None => Ok(()),
        }
    };
    for f in files {
        let text = std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
        step(&String::from_utf8_lossy(&text), &f.to_string_lossy())?;
    }
    step(after, "after")?;
    vm.collect();
    let said = said.borrow().clone();
    Ok(said)
}

/// On a thread with a stack like that of the browser.
fn deep<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn script(name: &'static str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/js");
    deep(move || run(&[dir.join("prelude.js"), dir.join(name)], "if (typeof done === 'function') done(); if (!count) throw 'nothing checked'")).unwrap();
}

#[test]
fn language() {
    script("language.js");
}
#[test]
fn builtins() {
    script("builtins.js");
}
#[test]
fn regexp() {
    script("regexp.js");
}
#[test]
fn later() {
    script("later.js");
}
#[test]
fn typed() {
    script("typed.js");
}
#[test]
fn collections() {
    script("collections.js");
}
#[test]
fn values() {
    script("values.js");
}
#[test]
fn temporal() {
    script("temporal.js");
}
#[test]
fn modules() {
    script("modules.js");
}

#[test]
fn a_script_that_never_ends_is_stopped() {
    deep(|| {
        let mut vm = Vm::new();
        let mut left = 3;
        vm.interrupt = Some(Box::new(move || {
            left -= 1;
            left > 0
        }));
        assert!(vm.eval("try { for (;;) ; } catch (e) { } finally { for (;;) ; }", "endless").is_err());
        assert!(vm.stopping);
        vm.stopping = false;
        vm.interrupt = None;
        assert_eq!(vm.eval("1 + 1", "next").ok(), Some(Value::int(2)));
    });
}

#[test]
fn memory_is_given_back() {
    deep(|| {
        let mut vm = Vm::new();
        vm.eval("var kept = []; for (let i = 0; i < 300000; i++) { let o = { i, s: 'n' + i, f() { return o; } }; if (i % 1000 == 0) kept.push(o); }", "much").unwrap();
        vm.collect();
        let v = vm.eval("kept.every((o, i) => o.f() === o && o.s === 'n' + i * 1000) && kept.length", "look").unwrap();
        assert_eq!(v, Value::int(300));
    });
}

#[test]
fn memory_that_was_given_back_is_used_again() {
    deep(|| {
        let mut vm = Vm::new();
        // Objects, strings, scopes, big numbers and symbols by turns, so that blocks go from one kind
        // to another, with holes in some. Collected with stretches of cells half used.
        for round in 0..12 {
            let kind = ["({ i })", "'s' + i", "() => i", "BigInt(i)", "Symbol(i)"][round % 5];
            vm.eval(&format!("var all = [], few = []; for (let i = 0; i < 30000; i++) {{ const v = {kind}; all.push(v); if (i % 97 == 0) few.push(v) }}"), "make").unwrap();
            vm.collect();
            vm.eval("all = null", "drop").unwrap();
            vm.collect();
            let is = ["v.i === i", "v === 's' + i", "v() === i", "v === BigInt(i)", "v.description === '' + i"][round % 5];
            let v = vm.eval(&format!("var more = Array.from({{ length: 5000 }}, (_, i) => [i, 'm' + i]); more.every(([i, s]) => s === 'm' + i) && few.length === 310 && few.every((v, n) => {{ const i = n * 97; return {is} }})"), "look").unwrap();
            assert_eq!(v, TRUE, "round {round}");
        }
    });
}

#[test]
fn errors_say_where() {
    deep(|| {
        let mut vm = Vm::new();
        let e = vm.eval("function f() {\n  null.x;\n}\nf();", "a.js").unwrap_err();
        let text = vm.describe(e);
        assert!(text.starts_with("TypeError: ") && text.contains("at f (a.js:2:") && text.contains("a.js:4:"), "{text}");
        let e = vm.eval("let = = 1", "b.js").unwrap_err();
        let text = vm.describe(e);
        assert!(text.starts_with("SyntaxError: ") && text.contains("b.js:1:"), "{text}");
    });
}

fn all(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            all(&p, out);
        } else if p.extension().is_some_and(|x| x == "js") {
            out.push(p);
        }
    }
}

/// What the zoo's tests ask for that Brio does not have: calls in tail position that take no room.
const LACKS: [&str; 2] = ["tail-calls.direct.js", "tail-calls.mutual.js"];

#[test]
fn the_zoo() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../zoo/work/javascript-zoo/conformance");
    let mut files = Vec::new();
    for d in ["es1", "es3", "es5"].into_iter().map(String::from).chain((6..=6).chain(2016..=2025).map(|y| format!("compat-table/es{y}"))) {
        all(&dir.join(d), &mut files);
    }
    let parts = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    let threads: Vec<_> = (0..parts)
        .map(|i| {
            let mine: Vec<PathBuf> = files.iter().skip(i).step_by(parts).cloned().collect();
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(move || {
                    let name = |f: &PathBuf| f.file_name().unwrap().to_string_lossy().into_owned();
                    let ok = |f: &PathBuf| run(std::slice::from_ref(f), "").is_ok_and(|said| said.contains(&format!("{}: OK", name(f))));
                    mine.iter().filter(|f| !LACKS.contains(&name(f).as_str()) && !ok(f)).map(name).collect::<Vec<_>>()
                })
                .unwrap()
        })
        .collect();
    let bad: Vec<String> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
    assert!(bad.is_empty(), "{} of {} failed: {bad:?}", bad.len(), files.len());
}

#[test]
fn accesses_that_share_a_place_keep_to_their_own_rules() {
    deep(|| {
        let mut vm = Vm::new();
        // Past half of the places a function has, the accesses of one name share one: fill them up first.
        let script = r#"
            const fixed = 1;
            var body = 'var s = 0;';
            for (let i = 0; i < 40000; i++) body += 's += o.q' + (i % 7) + ';';
            // Reading a property that cannot be written, and then writing it.
            body += 'var f = Object.freeze({ x: 1 }); out.read = f.x; f.x = 2; out.frozen = f.x;';
            // Reading a constant of the script, and then assigning to it.
            body += 'out.constant = fixed; try { fixed = 2; out.assigned = "no error"; } catch (e) { out.assigned = e.name; } out.after = fixed;';
            // Reading a global that cannot be written, and then writing it.
            body += 'out.nan = NaN; NaN = 5; out.nanAfter = NaN;';
            // Defining a property in a literal, and then setting one of that name where a setter waits for it.
            body += 'var lit = { zz: 1 }; var heir = Object.create(proto); heir.zz = 5; out.setter = [seen, Object.keys(heir).length, lit.zz];';
            // Setting a new property, and then defining it in a literal.
            body += 'var a = {}; a.yy = 1; var b = { yy: 2 }; out.defined = [a.yy, b.yy];';
            var seen = 0, proto = { set zz(v) { seen = v; } }, out = {};
            new Function('o', 'out', 'proto', body)({ q0: 1, q1: 1, q2: 1, q3: 1, q4: 1, q5: 1, q6: 1 }, out, proto);
            JSON.stringify([out.read, out.frozen, out.constant, out.assigned, out.after, String(out.nan), String(out.nanAfter), out.setter, out.defined, seen])
        "#;
        let v = vm.eval(script, "shared").unwrap();
        assert_eq!(vm.describe(v), r#"[1,1,1,"TypeError",1,"NaN","NaN",[5,0,1],[1,2],5]"#);
    });
}
