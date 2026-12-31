// Operators and conversions.
same([1 + '2', '3' * '4', 7 % -3, -7 % 3, 2 ** 10, 2 ** -1, 5 / 0, -5 / 0, 0 / 0], ['12', 12, 1, -1, 1024, 0.5, Infinity, -Infinity, NaN]);
same([5 & 3, 5 | 3, 5 ^ 3, ~5, -9 >> 1, -9 >>> 28, 1 << 31, 1 << 32], [1, 7, 6, -6, -5, 15, -2147483648, 1]);
same([2147483647 + 1, -2147483648 - 1, 65536 * 65536, 0 * -1], [2147483648, -2147483649, 4294967296, -0]);
same([1 < 2, 'b' > 'a', '10' < '9', '10' < 9, null >= 0, undefined == null, null == 0, NaN != NaN, '1' == 1, true == '1'], [true, true, true, false, true, true, false, true, true, true]);
same([typeof null, typeof undefined, typeof 1, typeof 1n, typeof '', typeof Symbol(), typeof {}, typeof print1], ['object', 'undefined', 'number', 'bigint', 'string', 'symbol', 'object', 'undefined']);
same([null ?? 1, 0 ?? 1, 0 || 2, 1 && 3, void 0], [1, 0, 2, 3, undefined]);
{
  let a = null, b = 0, c = 1, o = { x: { y: () => 5 } };
  a ??= 4; b ||= 5; c &&= 6;
  same([a, b, c, o?.x?.y?.(), o?.z?.y.w.q, o.z?.()], [4, 5, 6, 5, undefined, undefined]);
  same([delete o.x, 'x' in o, delete o?.nothing], [true, false, true]);
}
{
  let i = 5, o = { n: 1, get v() { return this.n; }, set v(x) { this.n = x * 2; } }, a = [1];
  same([i++, ++i, i--, --i, o.n++, ++o.n, o['n']--, a[0]++, ++a[0]], [5, 7, 7, 5, 1, 3, 3, 1, 3]);
  o.v = 4; o.v += 1; same(o.n, 18);
  let s = 'a'; s += 1; s += null; same(s, 'a1null');
  let x = 10n; x **= 3n; x -= 1n; x /= 7n; x %= 100n; x <<= 3n; x >>= 1n; x ^= 5n; x |= 8n; x &= 1023n; same(x, 173n);
}
throws(TypeError, () => 1n + 1);
throws(TypeError, () => null.x);
throws(TypeError, () => { const c = 1; c = 2; });
throws(ReferenceError, () => { early; let early = 1; });
throws(ReferenceError, () => nothing_here);
throws(TypeError, () => undefined());
throws(TypeError, () => new (() => 1)());
throws(TypeError, () => 1 in 'x');
throws(SyntaxError, () => eval('let a; let a;'));
throws(SyntaxError, () => new Function('return ]'));
throws(SyntaxError, () => eval('"use strict"; with (1) {}'));

// Variables and closures.
{
  const fs = []; for (let i = 0; i < 3; i++) fs.push(() => i++);
  same([fs[0](), fs[0](), fs[1](), fs[2]()], [0, 1, 1, 2]);
  var gs = []; for (var v = 0; v < 2; v++) gs.push(() => v);
  same(gs.map(g => g()), [2, 2]);
  const hs = []; for (const k in { a: 1, b: 2 }) hs.push(() => k); same(hs.map(h => h()), ['a', 'b']);
  function counter() { let n = 0; return { up: () => ++n, down: () => --n }; }
  const c = counter(); c.up(); c.up(); same(c.down(), 1);
}

// Control flow.
{
  let log = [];
  outer: for (let i = 0; i < 4; i++) { for (let j = 0; j < 4; j++) { if (j == 2) continue outer; if (i == 2) break outer; log.push(i * 10 + j); } }
  same(log, [0, 1, 10, 11]);
  let k = 0; do { k++; if (k == 3) continue; } while (k < 5); same(k, 5);
  while (true) { if (k-- < 0) break; } same(k, -2);
  const sw = x => { const l = []; switch (x) { case 1: l.push(1); case 2: l.push(2); break; default: l.push('d'); case 3: l.push(3); } return l; };
  same([sw(1), sw(2), sw(3), sw(9)], [[1, 2], [2], [3], ['d', 3]]);
  const f = (how) => { const l = []; for (const x of [1, 2]) { try { l.push('t' + x); if (how == 1) continue; if (how == 2) break; if (how == 3) throw 9; if (how == 4) return l; } catch (e) { l.push(e); } finally { l.push('f'); } } return l; };
  same([1, 2, 3, 4].map(f), [['t1', 'f', 't2', 'f'], ['t1', 'f'], ['t1', 9, 'f', 't2', 9, 'f'], ['t1', 'f']]);
  same((() => { try { return 1; } finally { return 2; } })(), 2);
  same((() => { try { try { throw 1; } finally { throw 2; } } catch { return 3; } })(), 3);
  same((() => { l: { break l; } return 'after'; })(), 'after');
  with ({ inside: 5 }) { var got = inside; } same(got, 5);
}

// Functions.
{
  function f(a, b = a + 1, ...c) { return [a, b, c, arguments.length]; }
  same([f(1), f(1, 2, 3, 4), f.length, f.name], [[1, 2, [], 1], [1, 2, [3, 4], 4], 1, 'f']);
  function sloppy(a) { arguments[0] = 9; return a; } same(sloppy(1), 9);
  function strict(a) { 'use strict'; arguments[0] = 9; return [a, this]; } same(strict(1), [1, undefined]);
  same([1, 2, 3].map((x, i) => ({ x, i })), [{ x: 1, i: 0 }, { x: 2, i: 1 }, { x: 3, i: 2 }]);
  same(Math.max(...[1, 5], ...new Set([7]), 2), 7);
  same(f.call(null, 1).length + f.apply(null, [1, 2]).length, 8);
  const b = f.bind({}, 7); same([b(8), b.name, b.length], [[7, 8, [], 2], 'bound f', 0]);
  same((function () { return typeof this; }).call(5), 'object');
  same((function g(n) { return n < 2 ? 1 : n * g(n - 1); })(10), 3628800);
  function N() { if (!new.target) return new N(); this.v = new.target === N; } same(N().v, true);
  same(new Function('a', 'b', 'return a*b')(6, 7), 42);
  same(eval('var made = 3; made + 1'), 4); same(made, 3); same((0, eval)('typeof fr'), 'undefined');
  throws(RangeError, function deep() { deep(); });
  same(((a, { b, c: [d] = [4] } = { b: 2 }) => [a, b, d])(1), [1, 2, 4]);
  same(hoisted(), 1); function hoisted() { return 1; }
}

// Patterns, spread and templates.
{
  const [a, , b = 3, ...r] = [1, 2, undefined, 4, 5], { x, y: { z = 6 } = {}, ...rest } = { x: 1, p: 2, q: 3 };
  same([a, b, r, x, z, rest], [1, 3, [4, 5], 1, 6, { p: 2, q: 3 }]);
  let m = 1, n = 2; [m, n] = [n, m]; same([m, n], [2, 1]);
  const o = {}; [o.a, o['b']] = 'hi'; ({ length: o.c } = 'four'); same(o, { a: 'h', b: 'i', c: 4 });
  same({ ...{ a: 1 }, b: 2, ...[9], ...null, ...'z' }, { 0: 'z', a: 1, b: 2 });
  same([...'añ😀'], ['a', 'ñ', '😀']);
  const tag = (s, ...v) => [s.raw.join('|'), s.join('|'), v]; same(tag`a${1}\n${2}c`, ['a|\\n|c', 'a|\n|c', [1, 2]]);
  same(`1${`2${3}`}4`, '1234'); throws(TypeError, () => { const [q] = 5; }); throws(TypeError, () => { const { q } = null; });
}

// Classes.
{
  class A {
    #secret = 1; static made = 0; static #hidden = 5; pub = this.#secret + 1;
    constructor(x) { this.x = x; A.made++; }
    get s() { return this.#secret; } set s(v) { this.#secret = v; }
    #priv() { return 'p' + this.x; } call() { return this.#priv(); }
    static has(o) { return #secret in o; } static get h() { return A.#hidden; }
    static { this.block = 'ran'; }
    ['comp' + 1]() { return 'c'; } who() { return 'A'; } *gen() { yield* [1, 2]; }
  }
  class B extends A { constructor() { super(5); this.y = super.who() + 'B'; } who() { return super.who() + '!'; } static make() { return new this(); } }
  const b = B.make(); b.s += 10;
  same([b.x, b.y, b.pub, b.s, b.call(), b.who(), b.comp1(), [...b.gen()]], [5, 'AB', 2, 11, 'p5', 'A!', 'c', [1, 2]]);
  same([A.made, A.block, A.h, A.has(b), A.has({}), B.name, b instanceof A, Object.getPrototypeOf(B) === A], [1, 'ran', 5, true, false, 'B', true, true]);
  throws(TypeError, () => A()); throws(TypeError, () => A.prototype.call.call({}));
  throws(ReferenceError, () => new (class extends A { constructor() { this.x; } })());
  class L extends Array { sum() { return this.reduce((p, q) => p + q, 0); } }
  const l = L.from([1, 2, 3]); same([l.sum(), l.map(x => x * 2).sum(), l.length, l instanceof L], [6, 12, 3, true]);
  class E extends Error { constructor(m) { super(m, { cause: 'c' }); this.name = 'E'; } } const e = new E('m'); same([String(e), e.cause, e instanceof Error], ['E: m', 'c', true]);
  const o = { __proto__: { hi() { return 'proto'; } }, hi() { return super.hi() + '+'; } }; same(o.hi(), 'proto+');
  class Acc { static accessorish = 1; 'quoted name' = 2; 5 = 3; } same(new Acc(), { 5: 3, 'quoted name': 2 });
}

// Generators and iteration.
{
  function* g(a) { try { const x = yield a; const y = yield x * 2; return y; } finally { yield 'cleanup'; } }
  const i = g(1); same([i.next(), i.next(5), i.return(7), i.next(), i.next()], [{ value: 1, done: false }, { value: 10, done: false }, { value: 'cleanup', done: false }, { value: 7, done: true }, { value: undefined, done: true }]);
  const j = g(1); j.next(); same(j.throw === g.prototype.throw, true); same(j.throw(3).value, 'cleanup');
  let closed = 0; const it = { [Symbol.iterator]() { let n = 0; return { next: () => ({ value: n++, done: false }), return() { closed++; return {}; } }; } };
  for (const v of it) if (v > 2) break; const [p, q] = it; same([closed, p, q], [2, 0, 1]);
  function* fib() { let [a, b] = [0, 1]; for (;;) { yield a; [a, b] = [b, a + b]; } } const out = []; for (const v of fib()) { if (v > 50) break; out.push(v); } same(out, [0, 1, 1, 2, 3, 5, 8, 13, 21, 34]);
  function* inner() { const r = yield 1; return r + 1; } function* outer() { const r = yield* inner(); yield r; } const k = outer(); k.next(); same(k.next(4).value, 5);
}

// Objects.
{
  const s = Symbol('s'), o = { b: 1, 2: 2, a: 3, 1: 4, [s]: 5, get g() { return 6; } };
  same(Reflect.ownKeys(o), ['1', '2', 'b', 'a', 'g', s]); same(Object.keys(o), ['1', '2', 'b', 'a', 'g']);
  const seen = []; for (const k in Object.create(o, { own: { value: 1, enumerable: true }, hid: { value: 1 } })) seen.push(k); same(seen, ['own', '1', '2', 'b', 'a', 'g']);
  const during = []; const d = { a: 1, b: 2, c: 3 }; for (const k in d) { during.push(k); delete d.b; d.z = 1; } same(during, ['a', 'c']);
  'use strict'; const fr = Object.freeze({ a: 1 }); fr.a = 2; same(fr.a, 1); throws(TypeError, function () { 'use strict'; fr.a = 2; });
  same(({ toString: () => 'T' }) + '' + { valueOf: () => 3 } * 2, 'T6'); same({ [Symbol.toPrimitive]: h => h } + '', 'default');
}
label: for (var z of [1]) continue label;
same(new Date(NaN) + '', 'Invalid Date');
same('\x41\u0042\u{1F600}\
c\0'.length, 6); same([0x1F, 0b101, 0o17, 1_000, .5, 1e3, 017], [31, 5, 15, 1000, 0.5, 1000, 15]);
if (true) { function block() { return 'b'; } } same(block(), 'b');
<!-- old comment
same(/[/]\/(?<n>a)/.exec('//a').groups.n, 'a');
// What the parser tries and takes back leaves no trace.
{
  let y, z; 1 ? (y = function () { if (1) { var t = 5, n; } return t; }, z = 2) : 0; same([y(), z, (function () { let t = 1; return t; })()], [5, 2, 1]);
  1 ? (z = function () { let t = 6; { let n = t; return n; } }) : 0; same(z(), 6);
  let deep = '1'; for (let i = 0; i < 40; i++) deep = '(y = function () { return ' + deep + '; })()'; same(eval(deep), 1);
  let args = '2'; for (let i = 0; i < 40; i++) args = '(async (a = 1) => a, ' + args + ')'; same(eval(args), 2);
  same(typeof async, 'undefined'); var async = (...a) => a.length; same([async (1, 2), async
  (3)], [2, 1]);
}

// A function with more property accesses than it has places to remember them in.
{
  let body = 'var s = 0;';
  for (let i = 0; i < 70000; i++) body += 's += o.p' + (i % 7) + ';';
  same(new Function('o', body + 'return s;')({ p0: 1, p1: 2, p2: 3, p3: 4, p4: 5, p5: 6, p6: 7 }), 280000);
}
