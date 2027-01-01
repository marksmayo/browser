//! Machine code against the interpreter: each script here must give the same with nothing compiled,
//! with what runs hot compiled, and with everything compiled. They are about the places where one
//! takes over from the other, and where what the code found out before stops being true.

use brio::jit::Mode;
use brio::value::*;
use brio::vm::Vm;

const MODES: [Mode; 3] = [Mode::Off, Mode::On, Mode::Always];

fn vm(mode: Mode) -> Vm {
    let mut vm = Vm::new();
    vm.set_jit(mode);
    vm
}

/// Run in all ways, and compare what the script ends with.
fn check(text: &str, want: &str) {
    for mode in MODES {
        let mut vm = vm(mode);
        let got = match vm.eval(text, "test") {
            Ok(v) => vm.describe(v),
            Err(e) => format!("threw {}", vm.describe(e).lines().next().unwrap_or("")),
        };
        assert_eq!(got, want, "{mode:?}: {text}");
        let compiles = cfg!(all(target_arch = "x86_64", any(windows, unix))) || cfg!(all(target_arch = "aarch64", unix));
        if compiles {
            assert_eq!(vm.native_size() > 0, mode != Mode::Off, "{mode:?} compiled or not: {text}");
        }
    }
}

#[test]
fn whole_numbers_become_fractions() {
    check("function f(n) { let s = 2147483000; for (let i = 0; i < n; i++) s += i; return s } f(600); f(3000)", "2151981500");
    check("function f(a, b) { return a * b } for (let i = 0; i < 1000; i++) f(i, 3); [Object.is(f(0, -1), -0), f(65536, 65536), f(-1, 0) === 0, 1 / f(-1, 0)].join()", "true,4294967296,true,-Infinity");
    check("function f(a) { return -a } for (let i = 0; i < 1000; i++) f(i); [1 / f(0), f(-2147483648), f(NaN), f('3')].join()", "-Infinity,2147483648,NaN,-3");
    check("function f(a, b) { return a % b } for (let i = 0; i < 1000; i++) f(i, 3); [1 / f(-4, 2), f(5, 0), f(5.5, 2), f(-7, 3)].join()", "-Infinity,NaN,1.5,-1");
    check("function f(a) { return a >>> 0 } for (let i = 0; i < 1000; i++) f(i); [f(-1), f(4294967295.7), f(NaN), f(1e20), f(-Infinity)].join()", "4294967295,4294967295,0,1661992960,0");
    check("function f(a) { a++; return a } for (let i = 0; i < 1000; i++) f(i); [f(2147483647), f(0.5), f('4')].join()", "2147483648,1.5,5");
    check("function f(a, b) { return [a < b, a <= b, a > b, a >= b, a == b, a != b] } for (let i = 0; i < 1000; i++) f(i, 3); f(NaN, NaN).concat(f(1.5, 2), f('b', 'a')).join()", "false,false,false,false,false,true,true,true,false,false,false,true,false,false,true,true,false,true");
}

#[test]
fn shapes_and_prototypes_change() {
    check("class A { get() { return 1 } } class B extends A {} const o = new B; function f() { return o.get() } let s = 0; for (let i = 0; i < 1000; i++) s += f(); B.prototype.get = () => 5; s += f(); delete B.prototype.get; s += f(); A.prototype.get = () => 7; s + f()", "1013");
    check("function P() { this.x = 1 } P.prototype.y = 2; function f(o) { return o.y } const o = new P; let s = 0; for (let i = 0; i < 1000; i++) s += f(o); o.y = 10; s += f(o); Object.setPrototypeOf(o, { z: 1 }); delete o.y; [s, f(o)].join()", "2010,");
    check("function f(o) { o.x = 1; return Object.keys(o).length } for (let i = 0; i < 1000; i++) f({}); Object.defineProperty(Object.prototype, 'x', { set() {}, configurable: true }); const r = f({}); delete Object.prototype.x; r", "0");
    check("function f(o) { 'use strict'; o.x = 1; return 'set' } for (let i = 0; i < 1000; i++) f({}); let r; try { r = f(Object.freeze({})) } catch (e) { r = e.name } r", "TypeError");
    check("globalThis.g = 1; function f() { return g } let s = 0; for (let i = 0; i < 1000; i++) s += f(); Object.defineProperty(globalThis, 'g', { get() { return 100 }, configurable: true }); s += f(); delete globalThis.g; s", "1100");
    check("globalThis.g = 1; function f() { return g } for (let i = 0; i < 1000; i++) f(); delete globalThis.g; let r; try { f() } catch (e) { r = e.name } r", "ReferenceError");
    check("const p = { get v() { return this.n } }; function f(o) { return o.v } let s = 0; for (let i = 0; i < 1000; i++) s += f({ n: 1, __proto__: p }); s", "1000");
    check("function f(g, p) { g.prototype = p } for (let i = 0; i < 1000; i++) f(function () {}, {}); function A() {} f(A, { x: 1 }); Object.freeze(A); A.prototype.x", "1");
}

#[test]
fn elements() {
    check("function f(a, i) { return a[i] } const a = [1, 2, 3]; for (let i = 0; i < 1000; i++) f(a, i % 3); a[5] = 9; Array.prototype[4] = 'p'; const r = [f(a, 3), f(a, 4), f(a, 5), f(a, 6), f(a, -1), f(a, 1.5), f(a, '1'), f('text', 1)].join(); delete Array.prototype[4]; r", ",p,9,,,,2,e");
    check("function f(a, i, v) { a[i] = v } const a = []; for (let i = 0; i < 1000; i++) f(a, i, i); f(a, 2000, 1); const z = Object.freeze([1]); f(z, 0, 5); [a.length, z[0], 1500 in a].join()", "2001,1,false");
    check("function f(a, i) { return a[i] } const b = new ArrayBuffer(16, { maxByteLength: 16 }), a = new Int32Array(b, 0, 4), t = new Int32Array(b); a[3] = 7; for (let i = 0; i < 1000; i++) f(a, 3); b.resize(8); const r = [f(a, 3), f(a, 0), f(t, 1), f(t, 3), t.length].join(); r", ",,0,,2");
    check("function f(a, i, v) { a[i] = v; return a[i] } const b = new Uint8Array(4), c = new Uint8ClampedArray(4), d = new Float32Array(4), e = new Uint32Array(2); for (let i = 0; i < 1000; i++) f(b, 1, i); const r = [f(b, 0, 257), f(b, 0, -1), f(b, 9, 1), f(c, 0, 300), f(c, 0, -5), f(c, 0, 1.5), f(c, 0, 2.5), f(c, 0, NaN), f(d, 0, 0.1), f(e, 0, -1), f(b, 0, 1e20), f(b, 0, '7')].join(); r", "1,255,,255,0,2,2,0,0.10000000149011612,4294967295,0,7");
    check("function f(a, i) { return a[i] } const a = new Float64Array(4); for (let i = 0; i < 1000; i++) f(a, 1); const b = a.buffer; b.transfer(); [f(a, 1), a.length].join()", ",0");
}

#[test]
fn exceptions() {
    check("function g(i) { if (i % 7 == 0) throw i; return 1 } function f(n) { let s = 0; for (let i = 0; i < n; i++) { try { s += g(i) } catch (e) { s += e } finally { s += 0.5 } } return s } f(1000)", "72428");
    check("function f(o) { let r = ''; for (let i = 0; i < 900; i++) { try { r = o.a.b } catch (e) { r = e.constructor === TypeError && e.message } } return r } f({})", "Cannot read properties of undefined (reading 'b')");
    check("function f() { try { return 1 } finally { return 2 } } let s = 0; for (let i = 0; i < 1000; i++) s += f(); s", "2000");
    check("let d = 0; function f() { d++; f() } let r; for (let i = 0; i < 3; i++) { try { f() } catch (e) { r = e.name } } [r, d > 1000].join()", "RangeError,true");
    check("class A { constructor(x) { this.x = x } } class B extends A { constructor(x) { if (x) super(x) } } let s = 0; for (let i = 1; i < 1000; i++) s += new B(i).x; let r; try { new B(0) } catch (e) { r = e.name } [s, r].join()", "499500,ReferenceError");
}

#[test]
fn between_the_two() {
    // Callbacks of Rust, getters, generators and `eval`, with compiled functions around them.
    check("function f(a) { return a.map(x => x * 2).reduce((x, y) => x + y, 0) } let s = 0; for (let i = 0; i < 600; i++) s += f([i, 1]); s", "360600");
    check("function* g(n) { for (let i = 0; i < n; i++) yield i } function f(n) { let s = 0; for (const x of g(n)) s += x; return s } f(1000)", "499500");
    check("function f([a, b], { c } = {}) { return a + b + (c ?? 1) } function* g() { yield 1; yield 2 } let s = 0; for (let i = 0; i < 1000; i++) s += f(g()); s", "4000");
    check("function f(a) { let b = 1; eval('b = a + 1'); return b } let s = 0; for (let i = 0; i < 500; i++) s += f(i); s", "125250");
    check("function f(a, b) { arguments[0] = 9; return a + arguments.length } function g(...r) { return r.length + f.apply(null, arguments) + f.call(null, 1) } let s = 0; for (let i = 0; i < 600; i++) s += g(1, 2, 3); s", "15000");
    check("function P(a) { this.n = arguments.length; a = 5; this.a = arguments[0]; this.i(...arguments) } P.prototype.i = function (x, ...r) { this.r = r.length; this.x = x }; let s = 0; for (let i = 0; i < 1000; i++) { const p = i % 2 ? new P(i, 1, 2) : new P; s += p.n + p.r + (p.a ?? 0) + (p.x ?? 0) } s", "7500");
    check("function f() { return this } let ok = true; for (let i = 0; i < 1000; i++) ok &&= f() === globalThis && typeof f.call(1) === 'object'; ok", "true");
    check("const l = []; function f(n) { for (let i = 0; i < n; i++) if (i % 300 == 0) l.push(() => i) } f(1000); l.map(g => g()).join()", "0,300,600,900");
    check("function f(n) { let s = 0; for (let i = 0; i < n; i++) { const o = { a: i, b: [i, { c: i }] }; s += o.b[1].c + `${i}`.length } return s } f(200000)", "20000988890");
    check("function T(n) { if (n) { this.l = new T(n - 1); this.r = new T(n - 1) } } T.prototype.n = function () { return this.l ? 1 + this.l.n() + this.r.n() : 1 }; new T(12).n()", "8191");
}

#[test]
fn it_can_be_stopped() {
    for mode in MODES {
        for text in ["for (;;);", "function f() { let i = 0; while (true) i++ } f()", "function f() { try { for (;;); } finally { for (;;); } } f()"] {
            let mut vm = vm(mode);
            let mut left = 5;
            vm.interrupt = Some(Box::new(move || {
                left -= 1;
                left > 0
            }));
            assert!(vm.eval(text, "test").is_err(), "{mode:?}: {text}");
        }
    }
}

#[test]
fn values_outlive_a_collection() {
    // Collect in the middle of calls, with values that only registers of compiled functions hold.
    for mode in MODES {
        let mut vm = vm(mode);
        let gc = vm.host_function("gc", 0, std::rc::Rc::new(|vm, _, _| {
            vm.collect();
            Ok(UNDEFINED)
        }));
        let global = vm.realm.global;
        vm.put_name(global, "gc", Value::obj(gc), HIDDEN);
        let v = vm.eval("function mk(i) { return { i, s: 'a' + i, l: [i] } } function f(i) { const a = mk(i), b = mk(i + 1); gc(); const c = mk(i + 2); return a.s + b.l[0] + c.i } let r; for (let i = 0; i < 500; i++) r = f(i); r", "test");
        assert_eq!(v.map(|v| vm.describe(v)).ok().as_deref(), Some("a499500501"), "{mode:?}");
    }
}
