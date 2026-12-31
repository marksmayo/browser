// Buffers of bytes and the arrays that look into them. Every failed check is told at the end.
var failed = [];
same = function (got, want) { count++; var g = text(got), w = text(want); if (g !== w) failed.push('check ' + count + ': got ' + g + ', not ' + w); };
throws = function (kind, f) { count++; try { f(); } catch (e) { if (!(e instanceof kind)) failed.push('check ' + count + ': threw ' + e); return; } failed.push('check ' + count + ': threw nothing'); };
var done = function () { if (failed.length) throw new Error(failed.join('\n')); };

// Buffers.
var b = new ArrayBuffer(8);
same([b.byteLength, b.resizable, b.maxByteLength, b.detached, ArrayBuffer.isView(b), Object.prototype.toString.call(b)], [8, false, 8, false, false, '[object ArrayBuffer]']);
same([new ArrayBuffer().byteLength, new ArrayBuffer(3.9).byteLength, new ArrayBuffer('2').byteLength], [0, 3, 2]);
throws(RangeError, function () { new ArrayBuffer(-1); });
throws(TypeError, function () { ArrayBuffer(8); });
var s = new Uint8Array([1, 2, 3, 4, 5]).buffer.slice(1, -1);
same([s.byteLength, Array.from(new Uint8Array(s))], [3, [2, 3, 4]]);
same([b.slice(6).byteLength, b.slice(-2, 100).byteLength, b.slice(5, 2).byteLength], [2, 2, 0]);
// Buffers that can grow.
var r = new ArrayBuffer(4, { maxByteLength: 16 });
same([r.resizable, r.byteLength, r.maxByteLength], [true, 4, 16]);
var whole = new Uint8Array(r), part = new Uint8Array(r, 2), fixed = new Uint8Array(r, 0, 4);
r.resize(8); same([r.byteLength, whole.length, part.length, part.byteOffset, fixed.length], [8, 8, 6, 2, 4]);
r.resize(3); same([whole.length, part.length, fixed.length, fixed.byteLength, fixed.byteOffset], [3, 1, 0, 0, 0]);
r.resize(1); same([part.length, part.byteOffset], [0, 0]);
throws(RangeError, function () { r.resize(17); });
throws(TypeError, function () { b.resize(4); });
throws(RangeError, function () { new ArrayBuffer(8, { maxByteLength: 4 }); });
// Handing the bytes over leaves the old buffer detached.
var from = new Uint8Array([1, 2, 3, 4]).buffer, view = new Uint8Array(from), to = from.transfer(6);
same([from.detached, from.byteLength, view.length, view.byteLength, view[0], to.byteLength, Array.from(new Uint8Array(to))], [true, 0, 0, 0, undefined, 6, [1, 2, 3, 4, 0, 0]]);
throws(TypeError, function () { from.slice(0); });
throws(TypeError, function () { from.transfer(); });
throws(TypeError, function () { new Uint8Array(from); });
same([to.transfer(2).byteLength, new ArrayBuffer(4, { maxByteLength: 8 }).transfer().resizable, new ArrayBuffer(4, { maxByteLength: 8 }).transferToFixedLength().resizable], [2, true, false]);

// Each kind of array holds its own kind of number.
var kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array];
same(kinds.map(function (K) { return K.BYTES_PER_ELEMENT; }), [1, 1, 1, 2, 2, 4, 4, 4, 8, 8, 8]);
same(kinds.map(function (K) { return K.prototype.BYTES_PER_ELEMENT === K.BYTES_PER_ELEMENT && K.name === new K(0)[Symbol.toStringTag] && Object.getPrototypeOf(K) === Object.getPrototypeOf(Int8Array); }).indexOf(false), -1);
var put = function (K, v) { var a = new K(1); a[0] = v; return a[0]; };
same([put(Int8Array, 128), put(Int8Array, -129), put(Uint8Array, 256), put(Uint8Array, -1), put(Uint8Array, 1.9), put(Uint8Array, -1.9)], [-128, 127, 0, 255, 1, 255]);
same([put(Int16Array, 32768), put(Uint16Array, 65537), put(Int32Array, 2147483648), put(Uint32Array, -1), put(Uint32Array, 4294967296 + 5)], [-32768, 1, -2147483648, 4294967295, 5]);
// Clamped: held within 0 to 255 and rounded to the nearest, halves to the even.
same([put(Uint8ClampedArray, 300), put(Uint8ClampedArray, -5), put(Uint8ClampedArray, 1.5), put(Uint8ClampedArray, 2.5), put(Uint8ClampedArray, 0.5), put(Uint8ClampedArray, 254.5), put(Uint8ClampedArray, NaN), put(Uint8ClampedArray, Infinity)], [255, 0, 2, 2, 0, 254, 0, 255]);
same([put(Int8Array, NaN), put(Int32Array, Infinity), put(Uint8Array, '7'), put(Uint8Array, undefined), put(Uint8Array, null), put(Uint8Array, true), put(Uint8Array, [9])], [0, 0, 7, 0, 0, 1, 9]);
same([put(Float32Array, 0.1) === Math.fround(0.1), put(Float32Array, 1e40), put(Float32Array, -0), put(Float64Array, 0.1), put(Float32Array, NaN), put(Float64Array, 'x')], [true, Infinity, -0, 0.1, NaN, NaN]);
same([put(BigInt64Array, 2n ** 63n), put(BigUint64Array, -1n), put(BigInt64Array, -1n), put(BigUint64Array, 2n ** 64n + 3n)], [-(2n ** 63n), 2n ** 64n - 1n, -1n, 3n]);
throws(TypeError, function () { put(BigInt64Array, 1); });
throws(TypeError, function () { put(Int8Array, 1n); });
throws(TypeError, function () { put(Int8Array, Symbol()); });
if (typeof Float16Array === 'function') same([Float16Array.BYTES_PER_ELEMENT, put(Float16Array, 1.5), put(Float16Array, 65520), put(Float16Array, 1 / 3) === Math.f16round(1 / 3)], [2, 1.5, Infinity, true]);

// Making them.
same([new Uint8Array().length, new Uint8Array(3), new Uint8Array([1, '2', 3.7]), new Uint8Array(new Set([4, 5])), new Uint8Array({ length: 2, 0: 7, 1: 8 })], [0, [0, 0, 0], [1, 2, 3], [4, 5], [7, 8]]);
same([new Int16Array(new Uint8Array([255, 1])), new Uint8Array(new Float64Array([1.9, -1, 300])), new Float32Array(new Int8Array([-1]))], [[255, 1], [1, 255, 44], [-1]]);
throws(TypeError, function () { new BigInt64Array(new Int8Array(1)); });
throws(TypeError, function () { new Int8Array(new BigInt64Array(1)); });
throws(TypeError, function () { Uint8Array(2); });
throws(RangeError, function () { new Uint8Array(-1); });
var buf = new ArrayBuffer(8), bytes = new Uint8Array(buf);
bytes.set([1, 2, 3, 4, 5, 6, 7, 8]);
var mid = new Uint8Array(buf, 2, 3);
same([mid, mid.byteOffset, mid.byteLength, mid.length, mid.buffer === buf, new Uint8Array(buf, 6)], [[3, 4, 5], 2, 3, 3, true, [7, 8]]);
throws(RangeError, function () { new Uint16Array(buf, 1); });
throws(RangeError, function () { new Uint16Array(new ArrayBuffer(3)); });
throws(RangeError, function () { new Uint8Array(buf, 9); });
throws(RangeError, function () { new Uint8Array(buf, 4, 5); });
// The same bytes seen two ways: the machine's byte order is the little end first on all that we run on.
same([new Uint16Array(buf, 0, 2), new Uint32Array(buf, 4, 1)[0].toString(16)], [[0x0201, 0x0403], '8070605']);
mid[0] = 99; same([bytes[2], mid[5], mid[-1], 5 in mid, '2' in mid, 3 in mid, '-0' in mid, Object.keys(mid)], [99, undefined, undefined, false, true, false, false, ['0', '1', '2']]);
// Writing outside does nothing, and no new numbered property can be made; other names are ordinary.
mid[7] = 1; mid[1.5] = 1; mid.name = 'm'; same([mid.length, mid[7], mid[1.5], mid.name, Object.isExtensible(mid)], [3, undefined, undefined, 'm', true]);
same(['use strict', (function () { 'use strict'; mid[9] = 1; return 'quiet'; })()][1], 'quiet');
same([Reflect.defineProperty(mid, 0, { value: 5 }), Reflect.defineProperty(mid, 9, { value: 5 }), Reflect.defineProperty(mid, 0, { get: function () {} }), Reflect.defineProperty(mid, 0, { value: 6, writable: false }), mid[0]], [true, false, false, false, 5]);
same([Object.getOwnPropertyDescriptor(mid, 0), delete mid[9], Reflect.deleteProperty(mid, 0)], [{ value: 5, writable: true, enumerable: true, configurable: true }, true, false]);
throws(TypeError, function () { Object.freeze(mid); });
same([Uint8Array.from('123'), Uint8Array.from([1, 2], function (v, i) { return v * 10 + i; }), Uint8Array.of(1, 2, 300), Int8Array.from({ length: 2 })], [[1, 2, 3], [10, 21], [1, 2, 44], [0, 0]]);
throws(TypeError, function () { Uint8Array.from.call(Array, [1]); });

// What arrays do, typed arrays do.
var a = new Int16Array([5, 1, 4, 2, 3]);
same([a.at(-1), a.at(9), a.indexOf(4), a.lastIndexOf(4), a.indexOf(9), a.includes(2), a.includes(2, 4), a.join(), a.join('-'), a.toString === Array.prototype.toString], [3, undefined, 2, 2, -1, true, false, '5,1,4,2,3', '5-1-4-2-3', true]);
same([new Float32Array([NaN]).includes(NaN), new Float32Array([NaN]).indexOf(NaN), new Float64Array([-0]).includes(0)], [true, -1, true]);
same([a.find(function (v) { return v < 4; }), a.findIndex(function (v) { return v < 4; }), a.findLast(function (v) { return v < 4; }), a.findLastIndex(function (v) { return v < 4; }), a.findIndex(function () { return false; })], [1, 1, 3, 4, -1]);
same([a.every(function (v) { return v > 0; }), a.some(function (v) { return v > 4; }), a.reduce(function (x, y) { return x + y; }), a.reduce(function (x, y) { return x + y; }, 10), a.reduceRight(function (x, y) { return x + '' + y; })], [true, true, 15, 25, '32415']);
throws(TypeError, function () { new Int8Array(0).reduce(function () {}); });
var seen = []; a.forEach(function (v, i, all) { seen.push(v * i + (all === a ? 0 : 100)); }); same(seen, [0, 1, 8, 6, 12]);
var m = a.map(function (v) { return v * 20000; }), f = a.filter(function (v) { return v % 2; });
same([m, m instanceof Int16Array, f, f.length], [[-31072, 20000, 14464, -25536, -5536], true, [5, 1, 3], 3]);
same([Array.from(a.keys()), Array.from(a.values()), Array.from(a.entries())[1], a[Symbol.iterator] === a.values, Array.from(a)], [[0, 1, 2, 3, 4], [5, 1, 4, 2, 3], [1, 1], true, [5, 1, 4, 2, 3]]);
// Sorting is by number unless told otherwise, with -0 before 0 and NaN last.
same([new Int16Array(a).sort(), a.toSorted(function (x, y) { return y - x; }), a, new Float64Array([0, NaN, -0, -Infinity, 3, -1]).sort(), new Uint8Array([10, 9, 1]).sort()], [[1, 2, 3, 4, 5], [5, 4, 3, 2, 1], [5, 1, 4, 2, 3], [-Infinity, -1, -0, 0, 3, NaN], [1, 9, 10]]);
throws(TypeError, function () { a.sort(1); });
same([a.toReversed(), new Int16Array(a).reverse(), a.with(0, 9), a.with(-1, 9)], [[3, 2, 4, 1, 5], [3, 2, 4, 1, 5], [9, 1, 4, 2, 3], [5, 1, 4, 2, 9]]);
throws(RangeError, function () { a.with(5, 0); });
same([new Int8Array(4).fill(7), new Int8Array(4).fill(7, 1, -1), new Int8Array(4).fill(7, -1), new Int8Array(4).fill(300)], [[7, 7, 7, 7], [0, 7, 7, 0], [0, 0, 0, 7], [44, 44, 44, 44]]);
same([new Int8Array([1, 2, 3, 4, 5]).copyWithin(0, 3), new Int8Array([1, 2, 3, 4, 5]).copyWithin(1, 0, 3), new Int8Array([1, 2, 3, 4, 5]).copyWithin(-2, 0)], [[4, 5, 3, 4, 5], [1, 1, 2, 3, 5], [1, 2, 3, 1, 2]]);
// A slice is a copy; a subarray is another window on the same bytes.
var sl = a.slice(1, 3), sub = a.subarray(1, 3);
sl[0] = 77; sub[1] = 88;
same([sl, sub, a, sub.buffer === a.buffer, sub.byteOffset, a.subarray(-2), a.subarray(3, 1).length, a.slice(-2), a.slice().buffer === a.buffer], [[77, 4], [1, 88], [5, 1, 88, 2, 3], true, 2, [2, 3], 0, [2, 3], false]);
// set copies in, from arrays and from other views, even of the same buffer.
var t = new Uint8Array(6); t.set([1, 2, 3]); t.set([9, 8], 4); t.set(new Uint16Array([258]), 3);
same(t, [1, 2, 3, 2, 9, 8]);
t.set(t.subarray(0, 3), 1); same(t, [1, 1, 2, 3, 9, 8]);
throws(RangeError, function () { t.set([1, 2], 5); });
throws(RangeError, function () { t.set([1], -1); });
throws(TypeError, function () { t.set(new BigInt64Array(1)); });
// There is no growing or shrinking them.
same(['push', 'pop', 'shift', 'unshift', 'splice', 'concat', 'flat', 'flatMap', 'toSpliced'].filter(function (n) { return n in a; }), []);
same([a.length, Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Int8Array.prototype), 'length').set, JSON.stringify(new Uint8Array([1, 2])), Array.isArray(a), ArrayBuffer.isView(a), Array.prototype.concat.call([], a).length], [5, undefined, '{"0":1,"1":2}', false, true, 1]);
same([new Uint8Array([1, 2]).toLocaleString(), String(new Float32Array([1.5, 2])), Array.prototype.slice.call(new Uint8Array([1, 2])), [...new Uint8Array([3, 4])]], ['1,2', '1.5,2', [1, 2], [3, 4]]);
// Kinds of array made by other kinds.
class Mine extends Uint8Array { static get [Symbol.species]() { return Uint16Array; } }
var mine = new Mine([1, 2, 3]);
same([mine instanceof Uint8Array, mine.map(function (v) { return v * 200; }), mine.slice(1).constructor.name, mine.filter(Boolean).BYTES_PER_ELEMENT, Mine.from([1]).constructor.name, Mine.of(1).constructor.name], [true, [200, 400, 600], 'Uint16Array', 2, 'Mine', 'Mine']);
// A window on the same bytes must still line up with the new kind's size.
throws(RangeError, function () { mine.subarray(1); });
// Bytes as text.
if (Uint8Array.fromHex) {
  same([Uint8Array.fromHex('00ffA0'), new Uint8Array([0, 255, 160]).toHex()], [[0, 255, 160], '00ffa0']);
  throws(SyntaxError, function () { Uint8Array.fromHex('abc'); });
  throws(SyntaxError, function () { Uint8Array.fromHex('zz'); });
}
// A view of a buffer that has shrunk away is out of bounds: it has no length and its methods refuse.
var gone = new ArrayBuffer(8, { maxByteLength: 8 }), over = new Uint8Array(gone, 4, 4);
gone.resize(6);
same([over.length, over.byteLength, over.byteOffset, over[0], Object.keys(over)], [0, 0, 0, undefined, []]);
throws(TypeError, function () { over.fill(0); });
throws(TypeError, function () { over.slice(); });
gone.resize(8); same([over.length, over.byteOffset], [4, 4]);

// Views that say how each number is laid out.
var d = new DataView(new ArrayBuffer(16), 2, 12);
same([d.byteOffset, d.byteLength, d.buffer.byteLength, Object.prototype.toString.call(d), ArrayBuffer.isView(d)], [2, 12, 16, '[object DataView]', true]);
d.setUint16(0, 0x1234); same([d.getUint8(0), d.getUint8(1), d.getUint16(0), d.getUint16(0, true), d.getInt16(0, false)], [0x12, 0x34, 0x1234, 0x3412, 0x1234]);
d.setUint16(0, 0x1234, true); same([d.getUint8(0), d.getUint16(0, true), new Uint8Array(d.buffer)[2]], [0x34, 0x1234, 0x34]);
d.setInt8(0, -1); same([d.getInt8(0), d.getUint8(0)], [-1, 255]);
d.setInt16(0, -2); same([d.getInt16(0), d.getUint16(0)], [-2, 65534]);
d.setInt32(0, -3); same([d.getInt32(0), d.getUint32(0), d.getInt32(0, true)], [-3, 4294967293, -33554433]);
d.setUint32(0, 0xdeadbeef); same([d.getUint32(0).toString(16), d.getUint32(0, true).toString(16), d.getUint8(3)], ['deadbeef', 'efbeadde', 0xef]);
d.setFloat32(0, 1.5); same([d.getFloat32(0), d.getUint32(0).toString(16)], [1.5, '3fc00000']);
d.setFloat64(0, -2.5, true); same([d.getFloat64(0, true), d.getUint8(7).toString(16), d.getFloat64(0) === -2.5], [-2.5, 'c0', false]);
d.setBigInt64(0, -5n); same([d.getBigInt64(0), d.getBigUint64(0), d.getUint8(7)], [-5n, 2n ** 64n - 5n, 251]);
d.setBigUint64(0, 1n, true); same([d.getBigUint64(0, true), d.getUint8(0), d.getBigUint64(0)], [1n, 1, 2n ** 56n]);
if (d.getFloat16) { d.setFloat16(0, 1.5); same([d.getFloat16(0), d.getUint16(0).toString(16)], [1.5, '3e00']); }
d.setUint8(11, 300); same([d.getUint8(11), d.setUint8(0), d.getUint8(0)], [44, undefined, 0]);
throws(RangeError, function () { d.getUint8(12); });
throws(RangeError, function () { d.getUint16(11); });
throws(RangeError, function () { d.getFloat64(5); });
throws(RangeError, function () { d.setInt32(-1, 0); });
throws(RangeError, function () { new DataView(new ArrayBuffer(4), 5); });
throws(RangeError, function () { new DataView(new ArrayBuffer(4), 2, 3); });
throws(TypeError, function () { new DataView({}); });
throws(TypeError, function () { DataView(new ArrayBuffer(1)); });
throws(TypeError, function () { d.setBigInt64(0, 1); });
same([new DataView(new ArrayBuffer(4)).byteLength, new DataView(new ArrayBuffer(4), 1).byteLength, new DataView(new ArrayBuffer(4), 4).byteLength], [4, 3, 0]);

// Shared memory and the operations that are whole.
var sh = new SharedArrayBuffer(16), ia = new Int32Array(sh);
same([sh.byteLength, Object.prototype.toString.call(sh), sh.growable, sh.slice(4).byteLength, sh instanceof ArrayBuffer], [16, '[object SharedArrayBuffer]', false, 12, false]);
same([Atomics.store(ia, 0, 5), Atomics.load(ia, 0), Atomics.add(ia, 0, 2), Atomics.load(ia, 0), Atomics.sub(ia, 0, 3), Atomics.and(ia, 0, 6), Atomics.or(ia, 0, 3), Atomics.xor(ia, 0, 5), Atomics.load(ia, 0)], [5, 5, 5, 7, 7, 4, 4, 7, 2]);
same([Atomics.exchange(ia, 1, 9), Atomics.compareExchange(ia, 1, 9, 4), Atomics.compareExchange(ia, 1, 9, 8), Atomics.load(ia, 1)], [0, 9, 4, 4]);
same([Atomics.store(ia, 2, 3.7), Atomics.load(ia, 2), Atomics.isLockFree(4), Atomics.notify(ia, 0, 1), Object.prototype.toString.call(Atomics)], [3, 3, true, 0, '[object Atomics]']);
same([Atomics.add(new Uint8Array(2), 0, 300), Atomics.add(new BigInt64Array(1), 0, 2n)], [0, 0n]);
throws(RangeError, function () { Atomics.load(ia, 4); });
throws(TypeError, function () { Atomics.load(new Float64Array(1), 0); });
throws(TypeError, function () { Atomics.load([1], 0); });
throws(TypeError, function () { Atomics.wait(new Int32Array(4), 0, 0, 0); });
var g = new SharedArrayBuffer(4, { maxByteLength: 8 }), gv = new Uint8Array(g);
g.grow(8); same([g.growable, g.byteLength, g.maxByteLength, gv.length], [true, 8, 8, 8]);
throws(RangeError, function () { g.grow(4); });
// The buffer shrinks while the arguments of an operation are converted.
['add', 'store', 'exchange', 'compareExchange'].forEach(function (op) {
  var b = new ArrayBuffer(16, { maxByteLength: 16 }), v = new Int32Array(b), less = { valueOf: function () { b.resize(4); return 1; } };
  throws(RangeError, function () { Atomics[op](v, 2, less, 1); });
});
