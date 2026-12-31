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

// Variables that change while an expression that has read them is still being evaluated.
(function () {
  var a = 1, b = 2, c, o = { x: 1, y: 2 }, l = [10, 20, 30, 40], i = 0;
  same([a + (a = 5), a], [6, 5]); a = 1; same([a + a++ + a, a], [4, 2]); a = 1; same([a + ++a + a, a], [5, 2]);
  a = 1; same([a * (b = 7) + b, b], [14, 7]); b = 2; same(a + (b += 1) + a, 5); same((a, b) + (b = 1), 4);
  a = 1; same([++a + (a = 10), a], [12, 10]); a = 1; same([++a + a++, a], [4, 3]); a = 1; same([++a < (a = 0), a], [false, 0]);
  a = 3; same([a - (c = a = 1), a, c], [2, 1, 1]); a = 3; same([(a = a + 1) + a, a], [8, 4]); a = 2; a = a * a + (a = 3); same(a, 7);
  a = 1; a = a++ + a; same(a, 3); a = 1; a = (a = 5, a + 1) + a; same(a, 11); a = 1; a = a || (a = 9); same(a, 1); a = 0; a = a || a + 4; same(a, 4);
  a = 0; a = (a = 3) ? a + 1 : a - 1; same(a, 4); a = 2; a += a += 3; same(a, 7); a = 2; a += a++; same(a, 4); a = 2; a *= (a = 5); same(a, 10);
  same([l[i] + l[++i] + l[i++] + l[i], i], [80, 2]); i = 0; l[i] = l[i = 2]; same([l, i], [[30, 20, 30, 40], 2]); i = 0; l[i++] = i; same(l[0], 1);
  i = 1; l[i] += (i = 3); same(l, [1, 23, 30, 40]); i = 0; l[++i] = l[++i] + i; same([l, i], [[1, 32, 30, 40], 2]); i = 0; same(l[i] + (l = [5])[i], 6);
  var p = o; p.x = (p = { x: 0 }, 7); same([o.x, p.x], [7, 0]); p = o; p.x += (p = { x: 0 }, 1); same([o.x, p.x], [8, 0]); p = o; p[(p = null, 'y')] = 4; same(o.y, 4);
  var f = function (x) { return x; }; same(f(a = 4, a = 5) + a, 9); same([f(a) + (a = 1), a], [6, 1]); same(f(a++) + f(a) + f(++a), 6);
  var u, n = null; a = 1; a = u == null ? a + 1 : 0; a = n != null ? 0 : a + 1; same(a, 3);
  var t = 0; try { t = t + (function () { throw 1; })(); } catch (e) { t += 10; } same(t, 10); try { t = (function () { throw 1; })(); } catch (e) { } same(t, 10);
  var w = 5; var w = w + 1; same(w, 6); var v = v; same(v, undefined); var q = q || 3; same(q, 3); var r1 = 1, r2 = r1 + (r1 = 4), r3 = r1; same([r1, r2, r3], [4, 5, 4]);
  var k = 5, s = ''; while (--k >= 2) s += k; same([s, k], ['432', 1]); k = 0; while (k++ < 3) s += k; same([s, k], ['432123', 4]); for (k = 3; k-- > 0;) s += k; same(s, '432123210');
  var big = 2147483647, h = 0.5, str = '7', z = big++; same([z, big, h++, h, str++, str], [2147483647, 2147483648, 0.5, 1.5, 7, 8]);
  var m = -2147483648, y = m--; same([y, m], [-2147483648, -2147483649]); var bi = 5n, bj = bi++; same([bj, bi], [5n, 6n]); bj = bi--; same([bj, bi], [6n, 5n]);
  var ob = { valueOf: function () { return 41; } }, was = ob++; same([was, ob], [41, 42]); throws(TypeError, function () { var sy = Symbol(); sy++; });
  let d1 = 1; d1 = d1 + (d1 = 2); same(d1, 3); let d2 = 1; d2 += d2++; same(d2, 2); const fn = function g() { g = 1; return typeof g; }; same(fn(), 'function');
  throws(TypeError, function () { const cc = 1; cc = cc + 1; }); throws(ReferenceError, function () { tdz = tdz + 1; let tdz = 0; });
  var named = function () { }; same(named.name, 'named'); var arrow; arrow = () => 1; same(arrow.name, 'arrow'); var K; K = class { }; same(K.name, 'K');
})();

// `== null`, and what `this` is in code that is not strict.
(function () {
  var seen = [], vals = [undefined, null, 0, '', false, NaN, {}, [], function () { }, Symbol(), 0n];
  for (var i = 0; i < vals.length; i++) { var x = vals[i]; seen.push((x == null ? 1 : 0) + (x != null ? 2 : 0) + (null == x ? 4 : 0) + (x === null ? 8 : 0)); if (x == null) seen.push('y'); if (!(x != null)) seen.push('z'); }
  same(seen, [5, 'y', 'z', 13, 'y', 'z', 2, 2, 2, 2, 2, 2, 2, 2, 2]);
  var n = 0, o = { link: { link: null } }; while (o != null) { o = o.link; n++; } same(n, 2); do { n--; } while (n != null && n > 0); same(n, 0);
  function self() { return this; } function kind() { return typeof this; } function strict() { 'use strict'; return this; }
  same([self() === globalThis, self.call(null) === globalThis, self.call(undefined) === globalThis, kind.call(5), kind.call('s'), kind.call(true), typeof self.call(5).valueOf()], [true, true, true, 'object', 'object', 'object', 'number']);
  same([strict(), strict.call(5), strict.call(null), self.call(o = {}) === o, new self() instanceof self, [1].map(kind)[0], [1].map(kind, 's')[0]], [undefined, 5, null, true, true, 'object', 'object']);
  Number.prototype.me = function () { return this; }; same([typeof (5).me(), (5).me() == 5, (5).me() === 5], ['object', true, false]); delete Number.prototype.me;
  function vars() { var a, b, c, d, e = 1, f, g; return [a, b, c, d, e, f, g, typeof this]; } same(vars.call(1), [undefined, undefined, undefined, undefined, 1, undefined, undefined, 'object']);
  function* gen() { yield typeof this; } same(gen.call(1).next().value, 'object'); function few(a, b, c) { var d; return [a, b, c, d]; } same(few(1), [1, undefined, undefined, undefined]);
})();

// `instanceof`, `new` and `apply` the quick way and the slow way give the same.
(function () {
  function A() { } function B() { } B.prototype = Object.create(A.prototype); function C() { return 5; } function D() { return [1]; }
  var a = new A(), b = new B(), out = [];
  for (var i = 0; i < 3; i++) out.push(a instanceof A, b instanceof A, a instanceof B, b instanceof B, 5 instanceof A, null instanceof A, Object.create(null) instanceof A, A instanceof Function);
  same(out.join(), 'true,true,false,true,false,false,false,true,true,true,false,true,false,false,false,true,true,true,false,true,false,false,false,true');
  var old = A.prototype; A.prototype = {}; same([a instanceof A, new A() instanceof A, b instanceof A], [false, true, false]); A.prototype = old; same(a instanceof A, true);
  Object.defineProperty(B, Symbol.hasInstance, { value: function (v) { return v === 1; } }); same([b instanceof B, 1 instanceof B], [false, true]);
  A.prototype = 5; throws(TypeError, function () { return a instanceof A; }); same(5 instanceof A, false); A.prototype = old;
  var bound = A.bind(null); same([a instanceof bound, b instanceof bound], [true, true]); throws(TypeError, function () { return a instanceof {}; });
  var p = new Proxy(a, { getPrototypeOf: function () { return B.prototype; } }); same([p instanceof A, a instanceof A], [true, true]);
  Object.setPrototypeOf(b, null); same(b instanceof A, false); var arrow = () => 1; throws(TypeError, function () { return a instanceof arrow; });
  same([typeof new C(), new C() instanceof C, new D() instanceof D, new D()], ['object', true, false, [1]]);
  function count() { return arguments.length; } function pass() { return count.apply(null, arguments); } function sum() { var s = 0; for (var i = 0; i < arguments.length; i++) s += arguments[i]; return s; }
  function via() { return sum.apply(this, arguments); } function cut() { arguments.length = 1; return sum.apply(null, arguments); } function hole() { delete arguments[0]; return count.apply(null, arguments) + ':' + sum.apply(null, arguments); }
  function mapped(x) { x = 10; return sum.apply(null, arguments); } function grown() { arguments[2] = 5; arguments.length = 3; return sum.apply(null, arguments); }
  same([pass(), pass(1, 2, 3), via(1, 2, 3), cut(1, 2, 3), hole(1, 2), mapped(1, 2), grown(1, 2), sum.apply(null, { length: 2, 0: 3, 1: 4 })], [0, 3, 6, 1, '2:NaN', 12, 8, 7]);
  function Node(k) { this.key = k; } Node.prototype.left = null; Node.prototype.right = null; var nodes = [], seen = '';
  for (var i = 0; i < 6; i++) { var n = new Node(i); if (i & 1) n.left = i; if (i & 2) n.right = -i; if (i == 5) { n.right = 9; n.left = 8; } nodes.push(n); }
  for (var j = 0; j < 3; j++) for (var i = 0; i < 6; i++) seen += nodes[i].left + ',' + nodes[i].right + ';'; same(seen.length, 3 * 'null,null;1,null;null,-2;3,-3;null,null;8,9;'.length);
  Node.prototype.left = 'L'; same([nodes[0].left, nodes[1].left, nodes[2].left, nodes[4].left], ['L', 1, 'L', 'L']); Object.defineProperty(Node.prototype, 'right', { get: function () { return 'G' + this.key; } });
  same([nodes[0].right, nodes[2].right, nodes[4].right], ['G0', -2, 'G4']);
})();

// `new` of plain functions, of classes, and of functions that return something.
(function () {
  function P(x, y) { this.x = x; this.y = y; } P.prototype.sum = function () { return this.x + this.y; };
  function Q() { return { q: 1 }; } function R(a) { this.a = a; return 7; } function S() { 'use strict'; this.t = new.target; }
  class K { constructor(v) { this.v = v; } } class F { f = 3; constructor() { this.g = this.f + 1; } } class D extends K { constructor() { super(9); this.d = 1; } }
  var out = [];
  for (var i = 0; i < 3; i++) { var p = new P(i, 2); out.push(p.sum(), p instanceof P, new P(1).y, new Q().q, new R(5).a, new S().t === S, new K(4).v, new F().g, new D().v + new D().d, Object.getPrototypeOf(new P()) === P.prototype); }
  same(out.join(), '2,true,,1,5,true,4,4,10,true,3,true,,1,5,true,4,4,10,true,4,true,,1,5,true,4,4,10,true');
  throws(TypeError, function () { K(1); }); P.prototype = null; same(Object.getPrototypeOf(new P(1, 2)), Object.prototype);
  var proto = { z: 1 }; P.prototype = proto; same([new P(1, 2).z, Object.getPrototypeOf(new P(1, 2)) === proto], [1, true]);
  function deep(n) { return n == 0 ? 0 : new Deep(n).n; } function Deep(n) { this.n = 1 + deep(n - 1); } same(deep(200), 200);
  function forever() { return new Forever(); } function Forever() { this.x = forever(); } throws(RangeError, forever);
})();

// Loops whose test at the end is one instruction with the jump back.
(function () {
  var log = [], i, n = 5, o, s;
  for (i = 0; i < n; i++) log.push(i); for (i = 0; i <= n; i += 2) log.push(i); for (i = n; i > 0; i--) log.push(i); for (i = n; i >= 3; i--) log.push(i);
  for (i = 0; i < 3; i++) log.push(i); for (i = 0; i <= 1; i++) log.push(i); for (i = 2; i > 0; i--) log.push(i); for (i = 1; i >= 0; i--) log.push(i);
  for (i = 0; i != 2; i++) log.push(i); for (i = 0; i !== 2; i++) log.push(i); i = 3; while (i) log.push(i--); i = 2; while (--i >= 0) log.push(i);
  o = { v: 1, next: { v: 2, next: { v: 3, next: null } } }; while (o != null) { log.push(o.v); o = o.next; } o = { v: 4, next: { v: 5 } }; do { log.push(o.v); o = o.next; } while (o != null);
  i = 0; do { log.push(i); } while (++i < 2); i = 0; do log.push(i); while (i++ < 1 && i < 9); for (i = 0; i < 4 && i != 2; i++) log.push(i); for (i = 0; i < 1 || i < 2; i++) log.push(i);
  for (i = 0.5; i < 2; i++) log.push(i); for (s = 'a'; s < 'aaa'; s += 'a') log.push(s); for (i = 0; !(i >= 2); i++) log.push(i);
  i = 0; while (true) { if (++i > 2) break; log.push(i); } i = 0; outer: for (; i < 3; i++) { for (var j = 0; j < 3; j++) { if (j == 1) continue outer; log.push(i * 10 + j); } }
  same(log.join(), '0,1,2,3,4,0,2,4,5,4,3,2,1,5,4,3,0,1,2,0,1,2,1,1,0,0,1,0,1,3,2,1,1,0,1,2,3,4,5,0,1,0,1,0,1,0,1,0.5,1.5,a,aa,0,1,1,2,0,10,20');
  var seen = 0, big = { valueOf: function () { seen++; return 3; } }; for (i = 0; i < big; i++) { } same([i, seen], [3, 4]);
  var count = 0; for (i = 0; i < 100000; i++) { count += i & 1; } same(count, 50000); function thrower() { for (var k = 0; k < { valueOf: function () { throw new RangeError('x'); } }; k++) { } } throws(RangeError, thrower);
  var c = 0; for (var a = 0; a < 3; a++) for (var b = 0; b < a; b++) c += b; same(c, 1); var u; i = 0; while (u != null) i++; same(i, 0); for (i = 0; i < u; i++) { } same(i, 0); for (i = 0; i < NaN; i++) { } same(i, 0);
})();

// Numbers that become 32-bit integers, and arithmetic on numbers with fractions.
(function () {
  var v = [2147483647.5, 2147483648, -2147483648.9, -2147483649, 4294967296.5, 4294967295, 9007199254740992, -9007199254740992, 9e18, -9e18, 8.9e18, 9.1e18, 1e19, -1e19, 1e300, -1.5, 0.9, -0.9, 1e21, 12345678901234567890, 3000000000.7, -3000000000.7, NaN, Infinity, -Infinity], out = [], i;
  for (i = 0; i < v.length; i++) out.push(v[i] | 0);
  same(out.join(), '2147483647,-2147483648,-2147483648,2147483647,0,-1,0,0,-494665728,494665728,-2063990784,1074659328,-1981284352,1981284352,0,-1,0,0,-559939584,-350287872,-1294967296,1294967296,0,0,0');
  out = []; for (i = 0; i < v.length; i++) out.push(v[i] >> 1, v[i] & 0xffff, v[i] << 2, ~v[i], v[i] ^ 5);
  var want = []; for (i = 0; i < v.length; i++) { var n = v[i] | 0; want.push(n >> 1, n & 0xffff, n << 2, ~n, n ^ 5); } same(out.join(), want.join());
  same([3000000000.7 >>> 0, -1.5 >>> 0, 1e19 >>> 0, -3000000000.7 >>> 4], [3000000000, 4294967295, 2313682944, 80935456]);
  var a = 0.5, b = 0.25, c = 3, d = 1e308, n = NaN, z = -0;
  same([a + b, a - b, a * b, a + c, c + a, c - a, a * c, d + d, d * 10, -d - d, d - d, n + a, a * n, n - n, 1 / (z + z), 1 / (z * c), 1 / (z - z), 0.1 + 0.2, 1 / (a - a)],
    [0.75, 0.25, 0.125, 3.5, 3.5, 2.5, 1.5, Infinity, Infinity, -Infinity, 0, NaN, NaN, NaN, -Infinity, -Infinity, Infinity, 0.30000000000000004, Infinity]);
  var inf = d + d, nan = inf - inf, m = new Map([[nan, 1]]); same([nan !== nan, Object.is(nan, NaN), m.get(NaN), m.get(0 * inf), [nan].includes(NaN), isNaN(inf * 0), typeof (inf * 0)], [true, true, 1, 1, true, true, 'number']);
  var x = 2147483647, y = -2147483648; same([x + 1, y - 1, x * 2, x * x, y * y, y * -1, x + 0.5, 0 * -1, 1 / (0 * -1), 46341 * 46341, -46341 * 46341], [2147483648, -2147483649, 4294967294, 4611686014132420609, 4611686018427387904, 2147483648, 2147483647.5, -0, -Infinity, 2147488281, -2147488281]);
  x++; y--; same([x, y], [2147483648, -2147483649]); x = 2147483647; y = x++; same([x, y], [2147483648, 2147483647]); x = 1.5; x++; ++x; x--; same(x, 2.5); x = '5'; x++; same(x, 6); x = 10n; x++; same(x, 11n);
})();

// `==` and `===` of registers of every kind, in tests and as values.
(function () {
  var o = {}, p = {}, s = 'a', t = 'a', sym = Symbol(), u, n = null, vals = [0, 1, -0, 1.5, NaN, '1', '', 'a', true, false, null, undefined, o, p, sym, 1n, [1], { valueOf: function () { return 1; } }], out = '', i, j;
  for (i = 0; i < vals.length; i++) for (j = 0; j < vals.length; j++) { var a = vals[i], b = vals[j]; out += (a == b ? 1 : 0) + (a != b ? 2 : 0) + (a === b ? 4 : 0) + (a !== b ? 8 : 0) + (a == b) + (a === b) * 2; if (a == b) out += 'e'; if (a === b) out += 's'; }
  var h = 0; for (i = 0; i < out.length; i++) h = (h * 31 + out.charCodeAt(i)) | 0; same([out.length, h], [707, 1276051335]);
  var eq = 0, seq = 0; for (i = 0; i < vals.length; i++) for (j = 0; j < vals.length; j++) { if (vals[i] == vals[j]) eq++; if (vals[i] === vals[j]) seq++; } same([eq, seq], [59, 19]);
  same([o == o, o == p, o != p, o === o, o !== p, s == t, s === t, u == n, u === n, 1 == 1, 1 == 2, 1 === 1.0, 1 == '1', 1 === '1', 0 == -0, 0 === -0, NaN == NaN, sym == sym, 1n == 1, 1n === 1], [true, false, true, true, true, true, true, true, false, true, false, true, true, false, true, true, false, true, true, false]);
  var k = 0; for (i = 0; i !== 5; i++) k += i; for (i = 0; i != 5; i++) k += i; i = 0; while (i !== 3) i++; do { i--; } while (i != 0); same([k, i], [20, 0]);
  if (o === p) k = -1; if (o == p) k = -1; if (!(o !== p)) k = -1; if (i === 0) k++; if (i !== 0) k = -1; if (i === 0.5) k = -1; if (s === 0) k = -1; if (s !== 0) k++; same(k, 22);
})();

// `apply` and `call`, which the interpreter sees to itself when it can.
(function () {
  function show() { 'use strict'; return [this === undefined ? 'u' : this === null ? 'n' : typeof this === 'object' ? 'o' : String(this), arguments.length].concat([].slice.call(arguments)).join(); }
  function sloppy(a, b) { return [typeof this, this === globalThis, a, b, arguments.length].join(); }
  function fwd() { return show.apply(this, arguments); } function fwd2(a, b) { return show.apply(null, arguments); } function mapped(a) { a = 9; return show.apply(1, arguments); }
  var holes = [1, , 3], like = { length: 2, 0: 'x', get 1() { return 'y'; } }, big = [], i; for (i = 0; i < 5000; i++) big.push(i);
  same([show.apply(), show.apply(5), show.apply(5, null), show.apply(5, undefined), show.apply('s', [1, 2]), show.apply(null, holes), show.apply(undefined, like), show.apply({}, []), fwd(), fwd.call(7, 1, 2, 3), fwd2(1), fwd2(1, 2, 3), mapped(1, 2)],
    ['u,0', '5,0', '5,0', '5,0', 's,2,1,2', 'n,3,1,,3', 'u,2,x,y', 'o,0', 'o,0', 'o,3,1,2,3', 'n,1,1', 'n,3,1,2,3', '1,2,9,2']);
  same([show.call(), show.call(5), show.call(null, 1), show.call('s', 1, 2, 3), sloppy.call(), sloppy.call(5, 1), sloppy.apply(null, [1, 2, 3]), sloppy.apply('s', [1])], ['u,0', '5,0', 'n,1,1', 's,3,1,2,3', 'object,true,,,0', 'object,false,1,,1', 'object,true,1,2,3', 'object,false,1,,1']);
  same([show.apply(1, big).length, Math.max.apply(null, [1, 5, 3]), Math.max.call(null, 1, 5, 3), show.bind(4, 'b').apply(5, [1]), show.bind(4).call(5, 2), String.prototype.slice.call('hello', 1, 3), [].concat.apply([], [[1], [2]])], [show.apply(1, big).length, 5, 5, '4,2,b,1', '4,1,2', 'el', [1, 2]]);
  throws(TypeError, function () { show.apply(1, 5); }); throws(TypeError, function () { show.apply(1, 'ab'); }); throws(TypeError, function () { Function.prototype.apply.call({}, 1, []); }); throws(TypeError, function () { Function.prototype.call.call(5); });
  same([Function.prototype.apply.call(show, 1, [2]), Function.prototype.call.call(show, 1, 2), Function.prototype.call.apply(show, [1, 2]), Function.prototype.apply.apply(show, [1, [2, 3]]), show.call.call(show, 3), show.apply.apply(show, [3, [4]])], ['1,1,2', '1,1,2', '1,1,2', '1,2,2,3', '3,0', '3,1,4']);
  function Point(x, y) { this.x = x; this.y = y; } function Point3(x, y, z) { Point.call(this, x, y); this.z = z; } function Point4() { Point3.apply(this, arguments); this.w = arguments[3]; }
  var p = new Point4(1, 2, 3, 4); same([p.x, p.y, p.z, p.w, new Point3(5, 6, 7).y], [1, 2, 3, 4, 6]);
  function* gen(a) { yield this.v + a; } async function later(a) { return this.v + a; } var arrow = (a) => a * 2, seen = [];
  same([gen.call({ v: 1 }, 2).next().value, gen.apply({ v: 1 }, [3]).next().value, arrow.call(null, 4), arrow.apply(5, [5]), later.call({ v: 1 }, 1) instanceof Promise], [3, 4, 8, 10, true]);
  class K { constructor() { this.k = 1; } static make() { return 'made' + this.name; } } throws(TypeError, function () { K.call({}); }); throws(TypeError, function () { K.apply({}, []); }); same(K.make.call({ name: 'X' }), 'madeX');
  function nt() { return new.target; } same([nt.call(1), nt.apply(1, [])], [undefined, undefined]);
  function depth(n) { return n == 0 ? 0 : 1 + depth.call(null, n - 1); } same(depth(300), 300); function depth2(n) { return n == 0 ? 0 : 1 + depth2.apply(null, [n - 1]); } same(depth2(300), 300);
  function endless() { return endless.apply(this, arguments); } throws(RangeError, endless); function endless2() { return endless2.call(this); } throws(RangeError, endless2);
  var huge = []; huge.length = 200000; for (i = 0; i < 200000; i += 1000) huge[i] = 0; var r; try { r = show.apply(1, huge.fill(0)).length > 0; } catch (e) { r = e instanceof RangeError; } same(r, true);
  var own = function () { return 'f'; }; own.apply = function () { return 'mine'; }; own.call = function (a) { return 'mine' + a; }; same([own.apply(1, [2]), own.call(3)], ['mine', 'mine3']);
  var keep = Function.prototype.apply, keep2 = Function.prototype.call; Function.prototype.apply = function () { return 'changed'; }; Function.prototype.call = function () { return 'changed2'; };
  var got = [show.apply(1, [2]), show.call(1), keep.call(show, 1, [2])]; Function.prototype.apply = keep; Function.prototype.call = keep2; same(got, ['changed', 'changed2', 'changed2']); same(show.apply(1, [2]), '1,1,2');
  function order() { seen.push('f'); } order.apply((seen.push('this'), 1), (seen.push('args'), [])); same(seen, ['this', 'args', 'f']);
  function thrower() { throw new Error('inside'); } var msg; try { thrower.apply(1, []); } catch (e) { msg = e.message; } same(msg, 'inside'); try { thrower.call(1); } catch (e) { msg = e.message + 2; } same(msg, 'inside2');
  function args() { return arguments; } var ar = args(1, 2, 3); ar[1] = 'b'; ar.length = 2; same(show.apply(0, ar), '0,2,1,b'); ar = args(1, 2); delete ar[0]; same(show.apply(0, ar), '0,2,,2'); ar = args(1); Object.defineProperty(ar, 'length', { get: function () { return 3; } }); same(show.apply(0, ar), '0,3,1,,');
  function strictArgs() { 'use strict'; return arguments; } same([show.apply(0, strictArgs(1, 2)), typeof args(1).callee, Object.keys(args(1, 2)).join(), args(1, 2).length, Object.getOwnPropertyNames(args(1)).sort().join()], ['0,2,1,2', 'function', '0,1', 2, '0,callee,length']);
})();

// What is in use stays, through several collections, whatever kind of thing points to it.
(function () {
  function tree(d, tag) { return d == 0 ? { leaf: [tag, d, tag + 0.5], text: 'leaf ' + tag } : { left: tree(d - 1, tag * 2), right: tree(d - 1, tag * 2 + 1), tag: tag }; }
  function sum(t) { return t.leaf ? t.leaf[0] + t.leaf[2] + t.text.length : sum(t.left) + sum(t.right) + t.tag; }
  var root = tree(9, 1), want = sum(root), list = null, i, n = 0;
  for (i = 0; i < 3000; i++) list = { next: list, value: i, name: 'n' + i };
  var counter = (function () { var a = 1, b = [2], c = { d: 3 }, e = 'four', f = 5n, g = Symbol('six'); return function () { return [a++, b[0], c.d, e, f, g.description].join(); }; })();
  var map = new Map(), set = new Set(), weak = new WeakMap(), keys = [], chain = {}, k = chain;
  for (i = 0; i < 500; i++) { var key = { i: i }; keys.push(key); map.set(key, { v: i }); set.add('s' + i); weak.set(key, { w: i, self: key }); }
  for (i = 0; i < 50; i++) { var next = { step: i }; weak.set(k, next); k = next; }
  var rope = ''; for (i = 0; i < 2000; i++) rope += String.fromCharCode(97 + i % 26) + (i % 7 == 0 ? '\u0161' : '');
  function* gen() { var held = { g: 1 }; while (true) { held.g += yield held.g; } } var it = gen(); it.next();
  var bound = function (a, b) { return this.t + a.x + b; }.bind({ t: 1 }, { x: 2 }), proxy = new Proxy({ p: 7 }, { get: function (t, key) { return key == 'q' ? 8 : t[key]; } });
  var typed = new Float64Array([1.5, 2.5]), view = new Uint8Array(typed.buffer), sym = Symbol('held'), bysym = {}; bysym[sym] = { s: 9 };
  var re = /a(b+)c/g, date = new Date(86400000), big = 2n ** 100n, settled = 0, promise = Promise.resolve({ p: 1 }).then(function (v) { settled = v.p; return v; });
  var ref = new WeakRef(root), boxed = [new Number(1.5), new String('boxed'), Object(sym), Object(3n)], args = (function () { return arguments; })({ a: 1 }, 'two');
  var getter = { get v() { return root.tag; } }, cls = class A { #secret = { z: 26 }; static made = { m: 1 }; read() { return this.#secret.z; } }, inst = new cls();
  // Enough new things to have what was made above looked at again and again; some of them kept.
  var some = [], junk;
  for (i = 0; i < 700000; i++) { junk = { a: i, b: [i, i + 1], c: 'junk' + (i & 255) }; if (i % 9973 == 0) some.push(junk); n += junk.b[1] - junk.a; }
  same([n, some.length, some[70].a, some[70].b, some[70].c], [700000, 71, 698110, [698110, 698111], 'junk254']);
  same(sum(root), want); for (i = 2999, k = list; k; k = k.next, i--) if (k.value != i || k.name != 'n' + i) throw new Error('list ' + i); same(i, -1);
  same([counter(), counter()], ['1,2,3,four,5,six', '2,2,3,four,5,six']);
  same([map.size, set.size, map.get(keys[499]).v, set.has('s250'), weak.get(keys[123]).w, weak.get(keys[7]).self === keys[7], weak.has({})], [500, 500, 499, true, 123, true, false]);
  for (i = 0, k = chain; weak.has(k); i++) k = weak.get(k); same([i, k.step], [50, 49]);
  same([rope.length, rope.charCodeAt(0), rope.slice(-3), rope.indexOf('\u0161'), it.next(4).value, it.next(5).value, bound(3), proxy.p, proxy.q], [2286, 97, 'vwx', 1, 5, 10, 6, 7, 8]);
  same([typed[1], view.length, bysym[sym].s, sym.description, re.exec('xabbbc')[1], re.lastIndex, date.getTime(), String(big), ref.deref() === root], [2.5, 16, 9, 'held', 'bbb', 6, 86400000, '1267650600228229401496703205376', true]);
  same([boxed[0] + 1, boxed[1].length, boxed[2].description, boxed[3] + 1n, args[0].a, args[1], args.length, getter.v, inst.read(), cls.made.m, typeof promise.then], [2.5, 5, 'held', 4n, 1, 'two', 2, 1, 26, 1, 'function']);
})();
