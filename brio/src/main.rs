//! A shell for Brio: runs files, or what is typed.

use brio::object::Desc;
use brio::value::*;
use brio::vm::{Host, Vm};
use std::io::Write;
use std::rc::Rc;

/// Small pieces of memory come from lists of our own.
#[global_allocator]
static POOL: brio::pool::Pool = brio::pool::Pool;

struct Shell;

impl Host for Shell {
    fn resolve(&mut self, name: &str, from: &str, _: Gc<brio::realm::Realm>) -> Result<String, String> {
        let base = std::path::Path::new(from).parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let path = std::fs::canonicalize(base.join(name)).map_err(|e| format!("Cannot find module '{name}': {e}"))?;
        Ok(path.to_string_lossy().into_owned())
    }
    fn load(&mut self, full: &str) -> Result<(String, Vec<u16>), String> {
        let text = std::fs::read(full).map_err(|e| format!("Cannot read module '{full}': {e}"))?;
        Ok((full.to_string(), String::from_utf8_lossy(&text).encode_utf16().collect()))
    }
}

/// A value for people to read.
fn show(vm: &mut Vm, v: Value, deep: u32) -> String {
    if let Some(o) = v.to_obj() {
        if o.class == Class::Error {
            return vm.describe(v);
        }
        if o.has(CALLABLE) {
            return "[Function]".into();
        }
        if deep > 2 {
            return "[...]".into();
        }
        let array = o.class == Class::Array;
        if !array && o.class != Class::Object {
            return vm.describe(v);
        }
        let mut parts = Vec::new();
        for k in vm.own_keys(o).unwrap_or_default().into_iter().take(100) {
            match vm.get_own(o, k) {
                Ok(Some(d @ Desc { .. })) if d.flags & ENUMERABLE != 0 => {
                    let x = if d.value.is_str() { format!("{:?}", d.value.as_str().to_string()) } else { show(vm, d.value, deep + 1) };
                    parts.push(if array && k.is_index() { x } else { format!("{}: {x}", vm.core.text_of(k)) });
                }
                _ => {}
            }
        }
        let s = parts.join(", ");
        return if array { format!("[{s}]") } else { format!("{{{s}}}") };
    }
    vm.describe(v)
}

fn setup(vm: &mut Vm, args: &[String]) {
    let global = vm.realm.global;
    let print: NativeFn = |vm, _, args| {
        let mut l = Vec::new();
        for &v in args.all() {
            l.push(if v.is_obj() { show(vm, v, 0) } else { vm.describe(v) });
        }
        println!("{}", l.join(" "));
        Ok(UNDEFINED)
    };
    vm.method_on(global, "print", 1, print);
    let c = vm.object();
    for n in ["log", "info", "debug", "warn", "error"] {
        vm.method_on(c, n, 1, print);
    }
    vm.put_name(global, "console", Value::obj(c), HIDDEN);
    let list = vm.object();
    let mut all = Vec::new();
    for a in args {
        all.push(vm.str(a));
    }
    let arr = vm.array(all);
    vm.put_name(global, "scriptArgs", Value::obj(arr), HIDDEN);
    vm.put_name(global, "$262", Value::obj(list), HIDDEN);
    vm.methods_on(
        list,
        &[
            ("createRealm", 0, |vm, _, _| {
                let r = vm.new_realm();
                let o = vm.object();
                vm.put_name(o, "global", Value::obj(r.global), ALL);
                Ok(Value::obj(o))
            }),
            ("evalScript", 1, |vm, _, args| {
                let s = vm.to_str(args.get(0))?.chars().units();
                vm.eval_units(s, "evalScript")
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
    let t = std::time::Instant::now();
    let p = vm.object();
    let now = vm.host_function("now", 0, Rc::new(move |_, _, _| Ok(Value::num(t.elapsed().as_secs_f64() * 1000.0))));
    vm.put_name(p, "now", Value::obj(now), HIDDEN);
    vm.put_name(global, "performance", Value::obj(p), HIDDEN);
    vm.methods_on(
        global,
        &[
            ("gc", 0, |vm, _, _| {
                vm.collect();
                Ok(UNDEFINED)
            }),
            ("load", 1, |vm, _, args| {
                let n = vm.to_text(args.get(0))?;
                match std::fs::read(&n) {
                    Ok(t) => vm.eval(&String::from_utf8_lossy(&t), &n),
                    Err(e) => vm.type_err(&format!("Cannot read {n}: {e}")),
                }
            }),
            ("queueMicrotask", 1, |vm, _, args| {
                vm.jobs.push_back(brio::builtins::promise::Job::Call(args.get(0), UNDEFINED));
                Ok(UNDEFINED)
            }),
            // Timers run in order of their time, without the wait.
            ("setTimeout", 2, |vm, _, args| {
                let t = vm.to_int(args.get(1))?;
                let mut r = vm.realm;
                let id = r.host.len() as i32 / 2 + 1;
                r.host.extend([args.get(0), Value::num(t.max(0.0))]);
                Ok(Value::int(id))
            }),
            ("clearTimeout", 1, |vm, _, args| {
                let i = vm.to_int(args.get(0))? as usize * 2;
                if i >= 2 && i <= vm.realm.host.len() {
                    vm.realm.host[i - 2] = UNDEFINED;
                }
                Ok(UNDEFINED)
            }),
        ],
    );
}

/// Read files without running them: as a script or else as a module.
fn check(vm: &mut Vm, files: &[String]) -> i32 {
    let mut code = 0;
    for f in files {
        let text: Vec<u16> = match std::fs::read(f) {
            Ok(t) => String::from_utf8_lossy(&t).encode_utf16().collect(),
            Err(e) => {
                eprintln!("Cannot read {f}: {e}");
                return 2;
            }
        };
        let options = |module| brio::parser::Options { module, strict: module, outer: None, eval: false };
        if let Err(e) = vm.parse(text.clone(), f, options(false)) {
            if vm.parse(text, f, options(true)).is_err() {
                println!("{}", vm.describe(e));
                code = 1;
            }
        }
    }
    code
}

fn main() {
    // Deep recursion in scripts needs more than what the system gives.
    let t = std::thread::Builder::new().stack_size(64 << 20).spawn(run).expect("a thread");
    std::process::exit(t.join().unwrap_or(101));
}

fn run() -> i32 {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // What is compiled to machine code; the environment variable BRIO_JIT says the same.
    let mut jit = None;
    if let Some(how) = args.first().and_then(|a| a.strip_prefix("--jit=")) {
        jit = brio::jit::Mode::named(how);
        if jit.is_none() {
            eprintln!("--jit is off, on or always, not {how}");
            return 2;
        }
        args.remove(0);
    }
    let module = args.first().is_some_and(|a| a == "-m" || a == "--module");
    if module {
        args.remove(0);
    }
    if args.first().is_some_and(|a| a == "--version") {
        println!("Brio {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    let mut vm = Vm::new();
    if let Some(mode) = jit {
        vm.set_jit(mode);
    }
    vm.host = Box::new(Shell);
    if args.first().is_some_and(|a| a == "--check") {
        return check(&mut vm, &args[1..]);
    }
    let expr = args.iter().position(|a| a == "-e");
    setup(&mut vm, &args);
    let mut code = 0;
    let mut one = |vm: &mut Vm, r: Res, echo: bool| {
        match r {
            Ok(v) if echo => println!("{}", show(vm, v, 0)),
            Ok(_) => {}
            Err(e) => {
                let _ = std::io::stdout().flush();
                eprintln!("Uncaught {}", vm.describe(e));
                code = 1;
            }
        }
        loop {
            vm.run_jobs();
            for (_, e) in std::mem::take(&mut vm.uncaught) {
                eprintln!("Uncaught {}", vm.describe(e));
                code = 1;
            }
            // The earliest timer, and the first of those.
            let mut r = vm.realm;
            let due = (0..r.host.len() / 2).filter(|&i| !r.host[i * 2].is_undef()).min_by(|&a, &b| r.host[a * 2 + 1].as_num().total_cmp(&r.host[b * 2 + 1].as_num()));
            let Some(i) = due else { break };
            let f = std::mem::replace(&mut r.host[i * 2], UNDEFINED);
            if let Err(e) = vm.call(f, UNDEFINED, &[]) {
                eprintln!("Uncaught {}", vm.describe(e));
                code = 1;
            }
        }
    };
    if let Some(i) = expr {
        let text = args.get(i + 1).cloned().unwrap_or_default();
        let r = vm.eval(&text, "-e");
        one(&mut vm, r, true);
        return code;
    }
    if args.is_empty() {
        for l in std::io::stdin().lines().map_while(Result::ok) {
            let r = vm.eval(&l, "input");
            one(&mut vm, r, true);
        }
        return 0;
    }
    for f in &args {
        let text = match std::fs::read(f) {
            Ok(t) => String::from_utf8_lossy(&t).into_owned(),
            Err(e) => {
                eprintln!("Cannot read {f}: {e}");
                return 2;
            }
        };
        let r = if module || f.ends_with(".mjs") { vm.eval_module(&text, f) } else { vm.eval(&text, f) };
        one(&mut vm, r, false);
    }
    code
}
