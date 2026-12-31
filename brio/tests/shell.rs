//! Brio's shell as it is run from a command line: files, what is given with `-e`, and what is typed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// A folder of the test's own, taken away again when the test is over.
struct Folder(PathBuf);

impl std::ops::Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Folder {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(name: &str, files: &[(&str, &str)]) -> Folder {
    let dir = std::env::temp_dir().join(format!("brio-shell-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    Folder(dir)
}

fn brio(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_brio")).args(args).current_dir(dir).stdin(Stdio::null()).output().unwrap()
}

/// What a run printed, what it complained of, and the code it ended with.
fn said(o: &Output) -> (String, String, Option<i32>) {
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    (text(&o.stdout), text(&o.stderr), o.status.code())
}

/// What an expression given with `-e` prints.
fn eval(dir: &Path, code: &str) -> String {
    let (out, err, status) = said(&brio(dir, &["-e", code]));
    assert_eq!((err.as_str(), status), ("", Some(0)), "{code}");
    out
}

#[test]
fn expressions_are_worked_out_and_shown() {
    let dir = folder("eval", &[]);
    assert_eq!(said(&brio(&dir, &["--version"])).0, format!("Brio {}\n", env!("CARGO_PKG_VERSION")));
    assert_eq!(eval(&dir, "1 + 1"), "2\n");
    assert_eq!(eval(&dir, "'text'"), "text\n");
    // Values are shown for people to read: what is in arrays and objects, but not without end.
    assert_eq!(eval(&dir, "[1, 'two', [3]]"), "[1, \"two\", [3]]\n");
    assert_eq!(eval(&dir, "({ a: 1, b: 'x', f() {} })"), "{a: 1, b: \"x\", f: [Function]}\n");
    assert_eq!(eval(&dir, "({ a: { b: { c: { d: 1 } } } })"), "{a: {b: {c: [...]}}}\n");
    assert_eq!(eval(&dir, "var a = [1]; a.name = 'n'; a"), "[1, name: \"n\"]\n");
    assert_eq!(eval(&dir, "Object.defineProperty({ seen: 1 }, 'hidden', { value: 2 })"), "{seen: 1}\n");
    assert_eq!(eval(&dir, "new RangeError('too far')").lines().next(), Some("RangeError: too far"));
    assert_eq!(eval(&dir, "new Map([[1, 2]])"), "[object Map]\n");
    assert_eq!(eval(&dir, "print(1, 'a', [2], { b: null }); console.log('logged'); console.error(undefined)"), "1 a [2] {b: null}\nlogged\nundefined\nundefined\n");
    // What is thrown and not caught is said, and the run has failed.
    let (out, err, status) = said(&brio(&dir, &["-e", "print('before'); throw new TypeError('no')"]));
    assert_eq!((out.as_str(), status), ("before\n", Some(1)));
    assert!(err.starts_with("Uncaught TypeError: no"), "{err}");
    let (_, err, status) = said(&brio(&dir, &["-e", "Promise.reject(new Error('lost'))"]));
    assert!(err.contains("Uncaught Error: lost") && status == Some(1), "{err}");
    let (_, err, status) = said(&brio(&dir, &["-e", "let = = 1"]));
    assert!(err.starts_with("Uncaught SyntaxError: ") && status == Some(1), "{err}");
}

#[test]
fn what_is_left_to_do_is_done_in_its_order() {
    let dir = folder("later", &[]);
    // Promise jobs before timers; timers by their time and then by when they were set; a timer taken back does not run.
    let code = "var t = setTimeout(() => print('never'), 5);
        setTimeout(() => print('ten'), 10); setTimeout(() => { print('zero'); queueMicrotask(() => print('after zero')); }, 0); setTimeout(() => print('also zero'));
        clearTimeout(t); clearTimeout(99); Promise.resolve().then(() => print('promise')); queueMicrotask(() => print('job')); print('first'); typeof performance.now()";
    assert_eq!(eval(&dir, code), "first\nnumber\npromise\njob\nzero\nafter zero\nalso zero\nten\n");
    let (out, err, status) = said(&brio(&dir, &["-e", "setTimeout(() => { throw new Error('late'); }); setTimeout(() => print('still'), 1)"]));
    assert_eq!((out.as_str(), status), ("2\nstill\n", Some(1)));
    assert!(err.contains("Uncaught Error: late"), "{err}");
    // What the tests of the language ask of a shell.
    assert_eq!(eval(&dir, "var r = $262.createRealm().global; [r.Array !== Array, r.eval('1 + 1'), $262.evalScript('var z = 5; z + 1'), z]"), "[true, 2, 6, 5]\n");
    assert_eq!(eval(&dir, "var b = new ArrayBuffer(8); $262.detachArrayBuffer(b); gc(); $262.gc(); b.byteLength"), "0\n");
    assert_eq!(eval(&dir, "scriptArgs.length"), "2\n");
}

#[test]
fn files_are_run_as_scripts_and_as_modules() {
    let dir = folder(
        "files",
        &[
            ("one.js", "var shared = 'one'; print('one runs');"),
            ("two.js", "print('two sees ' + shared); load('three.js'); print(typeof three);"),
            ("three.js", "function three() {}"),
            ("main.mjs", "import { twice } from './lib.mjs'; print(twice(21)); print(typeof this);"),
            ("lib.mjs", "export function twice(n) { return n * 2; }"),
            ("as-module.js", "import { twice } from './lib.mjs'; print(twice(4));"),
            ("lost.mjs", "import './no-such-file.mjs';"),
            ("bad.js", "var x = ;"),
            ("throws.js", "print('so far'); null.x;"),
            ("await.js", "await 1; export {};"),
        ],
    );
    // Scripts given together share what they declare.
    assert_eq!(said(&brio(&dir, &["one.js", "two.js"])), ("one runs\ntwo sees one\nfunction\n".into(), String::new(), Some(0)));
    assert_eq!(said(&brio(&dir, &["main.mjs"])), ("42\nundefined\n".into(), String::new(), Some(0)));
    assert_eq!(said(&brio(&dir, &["-m", "as-module.js"])).0, "8\n");
    assert_eq!(said(&brio(&dir, &["--module", "as-module.js"])).0, "8\n");
    // As a script, a file that imports is not one.
    let (_, err, status) = said(&brio(&dir, &["as-module.js"]));
    assert!(err.starts_with("Uncaught SyntaxError: ") && status == Some(1), "{err}");
    let (_, err, status) = said(&brio(&dir, &["lost.mjs"]));
    assert!(err.contains("Cannot find module './no-such-file.mjs'") && status == Some(1), "{err}");
    let (out, err, status) = said(&brio(&dir, &["throws.js", "one.js"]));
    assert_eq!((out.as_str(), status), ("so far\none runs\n", Some(1)), "the files after one that fails still run");
    assert!(err.starts_with("Uncaught TypeError: ") && err.contains("throws.js:1:"), "{err}");
    let (_, err, status) = said(&brio(&dir, &["one.js", "no-such-file.js"]));
    assert_eq!((err.lines().next().is_some_and(|l| l.starts_with("Cannot read no-such-file.js: ")), status), (true, Some(2)));
    let (_, err, status) = said(&brio(&dir, &["-e", "load('no-such-file.js')"]));
    assert!(err.starts_with("Uncaught TypeError: Cannot read no-such-file.js") && status == Some(1), "{err}");
    // Checked without being run: nothing is printed of a file that reads as a script or as a module.
    assert_eq!(said(&brio(&dir, &["--check", "one.js", "throws.js", "main.mjs", "await.js"])), (String::new(), String::new(), Some(0)));
    let (out, _, status) = said(&brio(&dir, &["--check", "one.js", "bad.js"]));
    assert!(out.starts_with("SyntaxError: ") && out.contains("bad.js:1:") && status == Some(1), "{out}");
    assert_eq!(said(&brio(&dir, &["--check", "no-such-file.js"])).2, Some(2));
}

#[test]
fn what_is_typed_is_answered_line_by_line() {
    let dir = folder("typed", &[]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_brio")).current_dir(&dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"var kept = 20\nkept + 1\nnope\n'still here'\n").unwrap();
    let (out, err, status) = said(&child.wait_with_output().unwrap());
    assert_eq!((out.as_str(), status), ("undefined\n21\nstill here\n", Some(0)));
    assert!(err.starts_with("Uncaught ReferenceError: "), "{err}");
}
