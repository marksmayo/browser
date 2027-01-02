// Arrays.
{
  const a = [5, 1, 4]; same([a.push(2, 3), a.pop(), a.shift(), a.unshift(9, 8), a], [5, 3, 5, 5, [9, 8, 1, 4, 2]]);
  same([a.slice(1, -1), a.splice(1, 2, 'x', 'y', 'z'), a], [[8, 1, 4], [8, 1], [9, 'x', 'y', 'z', 4, 2]]);
  same([[3, 1, 2].sort(), [10, 9, 1].sort(), [10, 9, 1].sort((p, q) => p - q), [1, 2, 3].reverse(), [1, , 3].sort()], [[1, 2, 3], [1, 10, 9], [1, 9, 10], [3, 2, 1], [1, 3, ,]]);
  same([[1, [2, [3, [4]]]].flat(), [1, [2, [3, [4]]]].flat(Infinity), [1, 2].flatMap(x => [x, x * 2])], [[1, 2, [3, [4]]], [1, 2, 3, 4], [1, 2, 2, 4]]);
  const n = [1, 2, 3, 4, 5]; same([n.filter(x => x & 1), n.reduce((p, q) => p + q), n.reduceRight((p, q) => p + '-' + q), n.some(x => x > 4), n.every(x => x > 1), n.find(x => x > 2), n.findIndex(x => x > 2), n.findLast(x => x < 4), n.findLastIndex(x => x < 0)], [[1, 3, 5], 15, '5-4-3-2-1', true, false, 3, 2, 3, -1]);
  same([n.indexOf(3), n.lastIndexOf(9), n.includes(NaN), [NaN].includes(NaN), [NaN].indexOf(NaN), n.at(-1), n.join('+'), [null, [1, 2], undefined].join()], [2, -1, false, true, -1, 5, '1+2+3+4+5', ',1,2,']);
  same([n.toReversed(), n.toSorted((p, q) => q - p), n.toSpliced(1, 3), n.with(0, 7), n], [[5, 4, 3, 2, 1], [5, 4, 3, 2, 1], [1, 5], [7, 2, 3, 4, 5], [1, 2, 3, 4, 5]]);
  same([Array(3).fill(0), [1, 2, 3, 4, 5].copyWithin(0, 3), Array.from({ length: 3 }, (_, i) => i * i), Array.of(7), [...n.entries()][1], [...n.keys()].length, [].concat(1, [2], [[3]])], [[0, 0, 0], [4, 5, 3, 4, 5], [0, 1, 4], [7], [1, 2], 5, [1, 2, [3]]]);
  const h = [1, , 3]; h.length = 5; same(h, [1, , 3, , ,]); h[10] = 1; same([h.length, 1 in h], [11, false]); h.length = 1; same(h, [1]); throws(RangeError, () => { h.length = -1; });
  const big = []; big[4000000] = 1; same([big.length, big.indexOf(1), Object.keys(big)], [4000001, 4000000, ['4000000']]);
  same(Array.prototype.map.call('abc', c => c + c), ['aa', 'bb', 'cc']); same(Array.prototype.push.call({ length: 2 }, 1), 3); throws(TypeError, () => [].reduce(() => 1));
  const many = Array.from({ length: 500 }, (_, i) => (i * 7919) % 500); same(many.sort((p, q) => p - q).every((v, i) => v === i), true);
  same(Object.groupBy(n, x => x % 2 ? 'odd' : 'even').odd, [1, 3, 5]); same(Map.groupBy(n, x => x > 2).get(true), [3, 4, 5]);
}
// Strings.
{
  const s = 'Hello, World'; same([s.length, s.charAt(1), s.charCodeAt(1), s.codePointAt(0), s.at(-1), s[99]], [12, 'e', 101, 72, 'd', undefined]);
  same([s.indexOf('o'), s.lastIndexOf('o'), s.includes('World'), s.startsWith('Hell'), s.endsWith('ld'), s.startsWith('W', 7)], [4, 8, true, true, true, true]);
  same([s.slice(-5, -1), s.substring(5, 1), s.substr(-5, 2), s.toUpperCase(), s.toLowerCase(), s.split(', '), 'abc'.split(''), 'a1b2'.split(/\d/), 'a1b'.split(/(\d)/)], ['Worl', 'ello', 'Wo', 'HELLO, WORLD', 'hello, world', ['Hello', 'World'], ['a', 'b', 'c'], ['a', 'b', ''], ['a', '1', 'b']]);
  same(['  x '.trim(), ' x '.trimStart(), ' x '.trimEnd(), 'x'.padStart(3, 'ab'), 'x'.padEnd(4, 'ab'), 'ab'.repeat(3), 'a-b-c'.replace('-', '+'), 'a-b-c'.replaceAll('-', '+')], ['x', 'x ', ' x', 'abx', 'xaba', 'ababab', 'a+b-c', 'a+b+c']);
  same(['abc'.replace(/(b)(c)/, '$2$1$$$&$`$\''), 'aBc'.replace(/[A-Z]/g, m => '_' + m.toLowerCase()), '2020-01'.replace(/(?<y>\d+)-(?<m>\d+)/, '$<m>/$<y>')], ['acb$bca', 'a_bc', '01/2020']);
  same(['\u00c5'.normalize('NFD').length, 'A\u030a'.normalize('NFC'), 'ß'.toUpperCase(), 'İ'.toLowerCase().length, 'ΑΣ'.toLowerCase(), 'a'.localeCompare('b'), String.fromCodePoint(128512), String.fromCharCode(65, 66), String.raw`\n${1}`], [2, 'Å', 'SS', 2, 'ας', -1, '😀', 'AB', '\\n1']);
  same(['\ud800'.isWellFormed(), '\ud800x'.toWellFormed(), 'x'.anchor('"'), 'b'.bold(), [...'ab'.matchAll(/./g)].map(m => m.index), 'xyx'.search(/y/), 'aXbX'.match(/X/g), 'q'.match(/z/)], [false, '\ufffdx', '<a name="&quot;">x</a>', '<b>b</b>', [0, 1], 1, ['X', 'X'], null]);
  throws(RangeError, () => 'x'.repeat(-1)); throws(RangeError, () => String.fromCodePoint(-1)); throws(TypeError, () => 'x'.startsWith(/x/)); throws(TypeError, () => String.prototype.trim.call(null));
  let long = ''; for (let i = 0; i < 5000; i++) long += i; same([long.length, long[4000], long.indexOf('4999')], [18890, '7', 18886]);
}
// Numbers and Math.
{
  same([(255).toString(16), (0.1).toString(2).length, (1e21).toString(), (1.005).toFixed(2), (1234.5678).toFixed(1), (0.00001234).toExponential(2), (1234.5678).toPrecision(6), (1e-7).toString(), (123456789012345680000).toString(), (-1.5).toFixed(0)], ['ff', 57, '1e+21', '1.00', '1234.6', '1.23e-5', '1234.57', '1e-7', '123456789012345680000', '-2']);
  same([Number(''), Number(' 12 '), Number('0x1f'), Number('1e3'), Number('12px'), Number(null), Number(undefined), Number([5]), Number('0b11'), Number(true), +new Date(5)], [0, 12, 31, 1000, NaN, 0, NaN, 5, 3, 1, 5]);
  same([parseInt('12px'), parseInt('ff', 16), parseInt('0x1f'), parseInt(''), parseFloat('3.14abc'), parseFloat('.5'), parseFloat('-Infinity')], [12, 255, 31, NaN, 3.14, 0.5, -Infinity]);
  same([Number.isInteger(5.0), Number.isSafeInteger(2 ** 53), Number.isNaN('x'), isNaN('x'), Number.EPSILON > 0, Number.MAX_SAFE_INTEGER, isFinite('5')], [true, false, false, true, true, 9007199254740991, true]);
  same([Math.round(-0.5), Math.round(2.5), Math.sign(-3), Math.trunc(-4.7), Math.cbrt(27), Math.hypot(3, 4), Math.fround(5.5), Math.clz32(1), Math.imul(0xffffffff, 5), Math.log2(8), Math.log10(1000), Math.min(), Math.max(1, NaN), Math.atan2(1, 1).toFixed(4), Math.expm1(0), Math.log1p(0), Math.f16round(1.1)], [-0, 3, -1, -4, 3, 5, 5.5, 31, -5, 3, 3, Infinity, NaN, '0.7854', 0, 0, 1.099609375]);
  for (const f of ['sin', 'cos', 'tan', 'asin', 'acos', 'atan', 'sinh', 'cosh', 'tanh', 'asinh', 'atanh', 'exp', 'sqrt', 'floor', 'ceil', 'abs']) same(typeof Math[f](0.5), 'number'); const r = Math.random(); same(r >= 0 && r < 1, true);
  throws(RangeError, () => (1).toFixed(101)); throws(RangeError, () => (1).toString(1)); same((1234567.891).toLocaleString(), '1,234,567.891');
}
// BigInt.
{
  const b = 2n ** 100n; same([b, -b / 7n, -b % 7n, b >> 90n, -b >> 90n, 1n << 70n, b & 0xffn, -1n & 0xffn, ~5n, b * b], [1267650600228229401496703205376n, -181092942889747057356671886482n, -2n, 1024n, -1024n, 1180591620717411303424n, 0n, 255n, -6n, 1606938044258990275541962092341162602522202993782792835301376n]);
  same([BigInt('0xff'), BigInt(12), BigInt.asIntN(8, 255n), BigInt.asUintN(8, -1n), (255n).toString(16), 1n < 2, 2n == 2, 10n > 9n, BigInt('-12')], [255n, 12n, -1n, 255n, 'ff', true, true, true, -12n]); throws(RangeError, () => 1n / 0n); throws(SyntaxError, () => BigInt('x')); throws(RangeError, () => BigInt(1.5)); throws(TypeError, () => +1n);
}
// Objects and Reflect.
{
  const o = Object.defineProperties({}, { a: { value: 1 }, b: { get() { return 2; }, enumerable: true, configurable: true } });
  same(Object.getOwnPropertyDescriptor(o, 'a'), { value: 1, writable: false, enumerable: false, configurable: false }); throws(TypeError, () => Object.defineProperty(o, 'a', { value: 2 }));
  same([Object.entries({ x: 1, y: 2 }), Object.values('ab'), Object.assign({}, { a: 1 }, null, { b: 2 }), Object.fromEntries([['k', 1]]), Object.is(-0, 0), Object.hasOwn(o, 'b'), o.propertyIsEnumerable('a'), Object.getOwnPropertyNames('ab')], [[['x', 1], ['y', 2]], ['a', 'b'], { a: 1, b: 2 }, { k: 1 }, false, true, false, ['0', '1', 'length']]);
  const text = Object.freeze(new String('ab')); same([Object.isFrozen(text), text[0], text.length, Object.isSealed(Object.seal(new String('ab')))], [true, 'a', 2, true]);
  const s = Object.seal({ q: 1 }); s.q = 2; delete s.q; s.r = 1; same([s, Object.isSealed(s), Object.isFrozen(s), Object.isExtensible(s), Object.isFrozen(Object.freeze([1]))], [{ q: 2 }, true, false, false, true]);
  same([Reflect.has({ a: 1 }, 'a'), Reflect.apply(Math.max, null, [1, 2]), Reflect.construct(Date, [5]).getTime(), Reflect.set({}, 'a', 1), Reflect.defineProperty(Object.freeze({}), 'a', {}), Reflect.getPrototypeOf([]) === Array.prototype, Reflect.setPrototypeOf(Object.preventExtensions({}), null), Reflect.deleteProperty({ a: 1 }, 'a')], [true, 2, 5, true, false, true, false, true]);
  same([Object.prototype.toString.call(null), Object.prototype.toString.call([]), String(new Map), `${function () {}}`, Object.prototype.toString.call({ [Symbol.toStringTag]: 'T' })], ['[object Null]', '[object Array]', '[object Map]', 'function () {}', '[object T]']);
  const p = { v: 1 }; p.__proto__ = { w: 2 }; same([p.w, p.hasOwnProperty('w'), Object.getPrototypeOf(p)], [2, false, { w: 2 }]); throws(TypeError, () => { const a = {}; Object.setPrototypeOf(a, Object.create(a)); }); p.__defineGetter__('gg', () => 3); same([p.gg, typeof p.__lookupGetter__('gg')], [3, 'function']);
}
// Proxy.
{
  const log = [], t = { a: 1 }, h = {}; for (const k of ['get', 'set', 'has', 'deleteProperty', 'ownKeys', 'getOwnPropertyDescriptor', 'defineProperty', 'getPrototypeOf', 'setPrototypeOf', 'isExtensible', 'preventExtensions']) h[k] = (...a) => { log.push(k); return Reflect[k](...a); };
  const p = new Proxy(t, h); p.a; p.b = 2; 'a' in p; delete p.b; Object.keys(p); Object.getPrototypeOf(p); Object.setPrototypeOf(p, null); Object.isExtensible(p); Object.preventExtensions(p);
  same(log, ['get', 'set', 'getOwnPropertyDescriptor', 'defineProperty', 'has', 'deleteProperty', 'ownKeys', 'getOwnPropertyDescriptor', 'getPrototypeOf', 'setPrototypeOf', 'isExtensible', 'preventExtensions']);
  const f = new Proxy(function () {}, { apply: (t, th, a) => a.length, construct: (t, a) => ({ n: a.length }) }); same([f(1, 2), new f(1).n], [2, 1]); throws(TypeError, () => new Proxy(Object.freeze({ a: 1 }), { get: () => 2 }).a); const r = Proxy.revocable({}, {}); r.revoke(); throws(TypeError, () => r.proxy.x); same(Array.isArray(new Proxy([], {})), true);
}
// Collections.
{
  const m = new Map([[NaN, 1], [0, 2]]); m.set(-0, 3).set('k', 4); same([m.get(NaN), m.get(0), m.size, m.delete('k'), m.has('k'), [...m.keys()]], [1, 3, 3, true, false, [NaN, 0]]); const seen = []; const grow = new Set([1]); for (const v of grow) { seen.push(v); if (v < 5) grow.add(v + 1); if (v == 3) grow.delete(4); } same(seen, [1, 2, 3]); m.clear(); same(m.size, 0); m.forEach(() => { throw 1; });
  const a = new Set([1, 2, 3]), b = new Set([2, 3, 4]); same([a.union(b), a.intersection(b), a.difference(b), a.symmetricDifference(b), a.isSubsetOf(b), new Set([2]).isSubsetOf(a), a.isSupersetOf(new Set([1])), a.isDisjointFrom(new Set([9]))], [new Set([1, 2, 3, 4]), new Set([2, 3]), new Set([1]), new Set([1, 4]), false, true, true, true]);
  const w = new WeakMap(), k = {}; w.set(k, 1); same([w.get(k), w.has({}), w.delete(k), w.has(k), new WeakRef(k).deref() === k, new WeakSet([k]).has(k)], [1, false, true, false, true, true]); throws(TypeError, () => w.set(1, 1)); throws(TypeError, () => Map());
}
// Typed arrays.
{
  const b = new ArrayBuffer(16, { maxByteLength: 32 }), d = new DataView(b); d.setInt16(0, -2); d.setFloat32(4, 1.5, true); d.setBigInt64(8, -5n); d.setUint8(3, 300); same([d.getUint16(0), d.getInt16(0, true), d.getFloat32(4, true), d.getBigUint64(8), d.getUint8(3), b.resizable], [65534, -257, 1.5, 18446744073709551611n, 44, true]); b.resize(24); same(b.byteLength, 24); throws(RangeError, () => d.getInt32(30)); const moved = b.transfer(); same([b.detached, moved.byteLength], [true, 24]);
  same([new Uint8ClampedArray([300, -5, 1.5, 2.5]), new Int8Array([200]), new Uint16Array([-1]), new Float32Array([0.1])[0] === 0.1, Uint8Array.from('123'), new Float16Array([1.1])[0], BigInt64Array.of(1n)], [[255, 0, 2, 2], [-56], [65535], false, [1, 2, 3], 1.099609375, [1n]]);
  const u = new Uint8Array([5, 1, 4, 2]); same([u.sort(), u.subarray(1, 3), u.slice(-2), u.map(x => x * 100), u.set([9, 8], 1), u, u.indexOf(8), u.join('-'), u.reverse(), u.fill(7, 2), u.at(-1), u.toSorted(), u.with(0, 3), u.findLast(x => x == 7), u.BYTES_PER_ELEMENT, u.includes(7), u.reduce((p, q) => p + q)], [u, u.subarray(1, 3), [4, 5], [100, 200, 144, 244], undefined, u, 2, '1-9-8-5', u, u, 7, [5, 7, 7, 8], [3, 8, 7, 7], 7, 1, true, 27]);
  u[10] = 1; same([u[10], u.length, '10' in u, Object.keys(u).length], [undefined, 4, false, 4]); throws(RangeError, () => new Uint16Array(new ArrayBuffer(3))); same([...u.entries()].length, 4);
}
// JSON.
{
  same(JSON.parse('{"a":[1,2,{"b":null}],"c":"\\u0041\\n","d":-1.5e2,"e":true}'), { a: [1, 2, { b: null }], c: 'A\n', d: -150, e: true }); same(JSON.parse('[1,2]', (k, v) => Array.isArray(v) ? v : v * 2), [2, 4]);
  for (const bad of ['', '{a:1}', '[1,]', "'x'", '01', '"\n"', '{"a":1', 'nul', '1 2']) throws(SyntaxError, () => JSON.parse(bad));
  same([JSON.stringify({ a: [1, undefined, () => 1], b: undefined, c: NaN, d: new Date(0), e: 'q"\u2028\ud800' }), JSON.stringify({ a: 1, b: [1, {}], c: [] }, null, 2), JSON.stringify({ a: 1, b: 2 }, ['b']), JSON.stringify([1], (k, v) => v === 1 ? 'one' : v, '--'), JSON.stringify({ toJSON: () => 5 }), JSON.stringify(undefined)], ['{"a":[1,null,null],"c":null,"d":"1970-01-01T00:00:00.000Z","e":"q\\"\u2028\\ud800"}', '{\n  "a": 1,\n  "b": [\n    1,\n    {}\n  ],\n  "c": []\n}', '{"b":2}', '[\n--"one"\n]', '5', undefined]);
  throws(TypeError, () => { const o = {}; o.o = o; JSON.stringify(o); }); throws(TypeError, () => JSON.stringify(1n));
}
// Dates.
{
  const d = new Date(Date.UTC(2024, 1, 29, 12, 30, 45, 678)); same([d.toISOString(), d.getTime(), d.getUTCDay(), d.toJSON(), d.toUTCString(), Date.parse('2024-02-29'), Date.parse('2024-02-29T12:30:45.678Z'), Date.parse('2024-02-29T12:30:45+02:00'), Date.parse('Thu, 29 Feb 2024 12:30:45 GMT')], ['2024-02-29T12:30:45.678Z', 1709209845678, 4, '2024-02-29T12:30:45.678Z', 'Thu, 29 Feb 2024 12:30:45 GMT', 1709164800000, 1709209845678, 1709202645000, 1709209845000]);
  d.setUTCMonth(12); same(d.toISOString(), '2025-01-29T12:30:45.678Z'); d.setUTCFullYear(2023, 5, 31); d.setUTCHours(25, 61, 61, 1001); same(d.toISOString(), '2023-07-02T02:02:02.001Z'); const l = new Date(2020, 0, 31, 10, 20, 30, 40); same([l.getFullYear(), l.getMonth(), l.getDate(), l.getHours(), l.getMinutes(), l.getSeconds(), l.getMilliseconds(), new Date(l.toString()).getTime() === l.getTime() - 40], [2020, 0, 31, 10, 20, 30, 40, true]);
  l.setMonth(1); same([l.getMonth(), l.getDate()], [2, 2]); l.setDate(0); l.setHours(1); l.setMinutes(2); l.setSeconds(3); l.setMilliseconds(4); same([l.getDate(), l.getHours(), l.getMinutes(), l.getSeconds()], [29, 1, 2, 3]); throws(RangeError, () => new Date(NaN).toISOString()); same([typeof Date(), typeof (new Date - 0), typeof (new Date + 0), Date.now() > 1.7e12, new Date(8.64e15 + 1).getTime(), typeof l.toLocaleDateString(), typeof l.toLocaleTimeString(), typeof l.toLocaleString(), typeof l.getTimezoneOffset()], ['string', 'number', 'string', true, NaN, 'string', 'string', 'string', 'number']);
}
// Symbols and errors.
{
  const s = Symbol('d'); same([s.toString(), s.description, Symbol.for('x') === Symbol.for('x'), Symbol.keyFor(Symbol.for('x')), Symbol.keyFor(s), Object(s) == s], ['Symbol(d)', 'd', true, 'x', undefined, true]); throws(TypeError, () => s + ''); throws(TypeError, () => new Symbol());
  const e = new TypeError('m', { cause: 1 }); same([e + '', e.cause, e.name, 'message' in e, typeof e.stack, Object.keys(e), new AggregateError([1], 'a').errors, Error('x') instanceof Error, Error.prototype.toString.call({ name: 'N', message: '' })], ['TypeError: m', 1, 'TypeError', true, 'string', [], [1], true, 'N']);
}
// Helpers of iterators, URIs and the rest.
{
  function* n() { let i = 0; while (true) yield i++; } same([n().filter(x => x % 2).map(x => x * x).drop(1).take(3).toArray(), n().take(5).reduce((a, b) => a + b), n().some(x => x > 5), n().take(3).every(x => x < 3), n().find(x => x > 7), [...Iterator.from({ next() { return { done: this.d = !this.d ? false : true, value: 1 }; } }).take(1)], n().take(2).flatMap(x => [x, x]).toArray()], [[9, 25, 49], 10, true, true, 8, [1], [0, 0, 1, 1]]); let t = 0; n().take(3).forEach(x => t += x); same(t, 3); throws(RangeError, () => n().take(-1));
  same([encodeURIComponent('a b&ü😀'), decodeURIComponent('%C3%BC%F0%9F%98%80'), encodeURI('http://x/?a=ü b#c'), decodeURI('%23%41'), escape('ü a'), unescape('%FC%20%u0041')], ['a%20b%26%C3%BC%F0%9F%98%80', 'ü😀', 'http://x/?a=%C3%BC%20b#c', '%23A', '%FC%20a', 'ü A']); throws(URIError, () => decodeURIComponent('%')); throws(URIError, () => encodeURIComponent('\ud800'));
  same([(x) => `a${x}b`, (x) => String.raw`${x}`, (x) => [x, `c`], (x) => (`${(x)}`) + `d`, { f: async (x) => `e` }.f].map(String), ['(x) => `a${x}b`', '(x) => String.raw`${x}`', '(x) => [x, `c`]', '(x) => (`${(x)}`) + `d`', 'async (x) => `e`']);
  same([globalThis === this, typeof nothing_at_all, isNaN(undefined), Function.prototype.toString.call(class Q { a() {} }), Function.prototype.toString.call(Math.max).includes('native code')], [true, 'undefined', true, 'class Q { a() {} }', true]);
}
// Shared memory.
{
  const i = new Int32Array(new SharedArrayBuffer(8)); same([Atomics.add(i, 0, 5), Atomics.sub(i, 0, 1), Atomics.or(i, 0, 3), Atomics.and(i, 0, 6), Atomics.xor(i, 0, 1), Atomics.exchange(i, 0, 9), Atomics.compareExchange(i, 0, 9, 1), Atomics.load(i, 0), Atomics.store(i, 1, 2), Atomics.isLockFree(4), Atomics.notify(i, 0, 1)], [0, 5, 4, 7, 6, 7, 9, 1, 2, true, 0]);
}
// Order for people.
{
  const order = (l, o) => [...l].sort((a, b) => a.localeCompare(b, undefined, o)).join(' ');
  same([order(['b', 'a', 'B', 'A', 'á', '_', '1', 'aa']), order(['f10', 'f9', 'F2', 'f02', 'f1b']), order(['f10', 'f9', 'F2', 'f1b'], { numeric: true }), order(['é10', 'é9', 'e2'], { numeric: true })], ['_ 1 a A á aa b B', 'f02 f10 f1b F2 f9', 'f1b F2 f9 f10', 'e2 é9 é10']);
  const c = (a, b, sensitivity, numeric) => a.localeCompare(b, 'en', { sensitivity, numeric });
  same([c('a', 'A', 'base'), c('a', 'á', 'base'), c('a', 'á', 'accent'), c('a', 'A', 'accent'), c('a', 'A', 'case'), c('a', 'á', 'case'), c('01', '1', 'base', true), c('x007', 'x7a', 'base', true), c('é007', 'é7a', 'base', true)], [0, 0, -1, 0, -1, 0, 0, -1, -1]);
}
