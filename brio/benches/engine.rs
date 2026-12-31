//! Benchmarks of Brio: starting an engine, reading the scripts the browser runs on every page and a
//! program of a size, and running small programs that each lean on one part of the engine.
//!
//!   cargo bench -p brio

use brio::parser::Options;
use brio::vm::Vm;
use divan::Bencher;

/// As in the browser and the shell.
#[global_allocator]
static POOL: brio::pool::Pool = brio::pool::Pool;

fn main() {
    divan::main();
}

/// A new engine with its built-in objects, as each page and each worker gets.
#[divan::bench]
fn new_vm(bencher: Bencher) {
    bencher.bench_local(|| divan::black_box(Vm::new()));
}

/// The scripts of the browser that each page reads before its own (the DOM, streams, workers and
/// IndexedDB), parsed and compiled to bytecode.
#[divan::bench(args = ["dom.js", "streams.js", "workers.js", "idb.js"])]
fn parse_prelude(bencher: Bencher, name: &str) {
    let text = match name {
        "dom.js" => include_str!("../../src/dom.js"),
        "streams.js" => include_str!("../../src/streams.js"),
        "workers.js" => include_str!("../../src/workers.js"),
        _ => include_str!("../../src/idb.js"),
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    bencher.with_inputs(Vm::new).bench_local_refs(|vm| {
        let options = Options { module: false, strict: false, outer: None, eval: false };
        let program = vm.parse(units.clone(), name, options);
        assert!(program.is_ok(), "{name} does not parse");
        divan::black_box(program.ok())
    });
}

const PROGRAMS: [(&str, &str); 19] = [
    ("arrays", include_str!("js/arrays.js")),
    ("bigint", include_str!("js/bigint.js")),
    ("closures", include_str!("js/closures.js")),
    ("collections", include_str!("js/collections.js")),
    ("dates", include_str!("js/dates.js")),
    ("exceptions", include_str!("js/exceptions.js")),
    ("generators", include_str!("js/generators.js")),
    ("interpreter", include_str!("js/interpreter.js")),
    ("json", include_str!("js/json.js")),
    ("numeric", include_str!("js/numeric.js")),
    ("objects", include_str!("js/objects.js")),
    ("polymorphic", include_str!("js/polymorphic.js")),
    ("promises", include_str!("js/promises.js")),
    ("proxies", include_str!("js/proxies.js")),
    ("recursion", include_str!("js/recursion.js")),
    ("regexp", include_str!("js/regexp.js")),
    ("sort", include_str!("js/sort.js")),
    ("strings", include_str!("js/strings.js")),
    ("typed", include_str!("js/typed.js")),
];

/// A program in `js`, read and run in an engine made beforehand, with the jobs its promises leave.
/// Each checks its own result, by a function `check` where that is known only after the jobs.
#[divan::bench(args = ["arrays", "bigint", "closures", "collections", "dates", "exceptions", "generators", "interpreter", "json", "numeric", "objects", "polymorphic", "promises", "proxies", "recursion", "regexp", "sort", "strings", "typed"])]
fn run(bencher: Bencher, name: &str) {
    let text = PROGRAMS.iter().find(|p| p.0 == name).expect("a program").1;
    bencher.with_inputs(Vm::new).bench_local_refs(|vm| {
        let done = vm.eval(text, name).and_then(|_| {
            vm.run_jobs();
            vm.eval("if (typeof check === 'function') check();", "check")
        });
        if let Err(e) = done {
            panic!("{name}: {}", vm.describe(e));
        }
    });
}

/// A program of a size, read and compiled without being run: so many functions of a few lines each.
#[divan::bench(args = [100, 1000])]
fn parse_program(bencher: Bencher, functions: usize) {
    let mut text = String::new();
    for i in 0..functions {
        text.push_str(&format!(
            "function f{i}(a, b) {{\n  let sum = 0;\n  for (let i = a; i < b; i++) {{\n    if (i % {m} === 0) sum += i * {i};\n    else sum -= `${{i}}-{i}`.length;\n  }}\n  return {{ sum, name: \"f{i}\", next: () => f{n}(a + 1, b) }};\n}}\n",
            m = i % 7 + 2,
            n = (i + 1) % functions,
        ));
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    bencher.with_inputs(Vm::new).bench_local_refs(|vm| {
        let options = Options { module: false, strict: false, outer: None, eval: false };
        let program = vm.parse(units.clone(), "program", options);
        assert!(program.is_ok(), "the program does not parse");
        divan::black_box(program.ok())
    });
}
