//! Benchmarks of Brio: starting an engine, reading the scripts the browser runs on every page, and
//! running small programs that each lean on one part of the engine.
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

const PROGRAMS: [(&str, &str); 7] = [
    ("arrays", include_str!("js/arrays.js")),
    ("closures", include_str!("js/closures.js")),
    ("json", include_str!("js/json.js")),
    ("numeric", include_str!("js/numeric.js")),
    ("objects", include_str!("js/objects.js")),
    ("regexp", include_str!("js/regexp.js")),
    ("strings", include_str!("js/strings.js")),
];

/// A program in `js`, read and run in an engine made beforehand. Each checks its own result.
#[divan::bench(args = ["arrays", "closures", "json", "numeric", "objects", "regexp", "strings"])]
fn run(bencher: Bencher, name: &str) {
    let text = PROGRAMS.iter().find(|p| p.0 == name).expect("a program").1;
    bencher.with_inputs(Vm::new).bench_local_refs(|vm| {
        if let Err(e) = vm.eval(text, name) {
            panic!("{name}: {}", vm.describe(e));
        }
    });
}
