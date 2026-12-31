// Maps, sets and their weak kin. Every failed check is told at the end.
var failed = [];
same = function (got, want) { count++; var g = text(got), w = text(want); if (g !== w) failed.push('check ' + count + ': got ' + g + ', not ' + w); };
throws = function (kind, f) { count++; try { f(); } catch (e) { if (!(e instanceof kind)) failed.push('check ' + count + ': threw ' + e); return; } failed.push('check ' + count + ': threw nothing'); };
var done = function () { if (failed.length) throw new Error(failed.join('\n')); };

// Maps keep keys of any kind, in the order they first came.
var o = {}, f = function () {}, m = new Map([[1, 'one'], ['1', 'text'], [o, 'object'], [NaN, 'nan'], [0, 'zero']]);
same([m.size, m.get(1), m.get('1'), m.get(o), m.get({}), m.get(NaN), m.get(-0), m.has(-0), m.has(2), m.get(2)], [5, 'one', 'text', 'object', undefined, 'nan', 'zero', true, false, undefined]);
same([m.set(1, 'uno') === m, m.size, Array.from(m.keys()).slice(0, 2), m.delete(1), m.delete(1), m.size, m.set(1, 'again').size, Array.from(m.keys()).pop()], [true, 5, [1, '1'], true, false, 4, 5, 1]);
// Minus zero is kept as zero.
same([Object.is(Array.from(new Map([[-0, 1]]).keys())[0], 0), Object.is(Array.from(new Set([-0]))[0], 0)], [true, true]);
same([Array.from(new Map([[1, 2], [3, 4]])), Array.from(new Map([[1, 2]]).entries()), Array.from(new Map([[1, 2]]).values()), Map.prototype[Symbol.iterator] === Map.prototype.entries, String(new Map().entries()), Object.prototype.toString.call(new Map())], [[[1, 2], [3, 4]], [[1, 2]], [2], true, '[object Map Iterator]', '[object Map]']);
var seen = []; new Map([['a', 1], ['b', 2]]).forEach(function (v, k, all) { seen.push(k + v + this.x + (all instanceof Map)); }, { x: '!' }); same(seen, ['a1!true', 'b2!true']);
// Entries added while going round are visited; those deleted before their turn are not.
var live = new Map([[1, 1], [2, 2], [3, 3]]), went = [];
for (var e of live) { went.push(e[0]); if (e[0] === 1) { live.delete(2); live.set(4, 4); } if (e[0] === 4 && !live.has(5)) live.set(5, 5); }
same(went, [1, 3, 4, 5]);
var it = live.keys(); live.clear(); same([it.next(), live.size, it.next().done], [{ value: undefined, done: true }, 0, true]);
// Deleting and adding the same key again during a walk brings it round again.
var again = new Set([1, 2]), turns = 0; for (var v of again) { if (turns++ < 3 && v === 1) { again.delete(1); again.add(1); } } same([turns, Array.from(again)], [4, [2, 1]]);
same([new Map().size, new Map(null).size, new Map(undefined).size, new Map(new Map([[1, 2]])).get(1), new Map([[1, 2], [1, 3]]).get(1), new Map([[1]]).has(1)], [0, 0, 0, 2, 3, true]);
throws(TypeError, function () { new Map([1, 2]); });
throws(TypeError, function () { new Map(5); });
throws(TypeError, function () { Map(); });
throws(TypeError, function () { Map.prototype.get.call(new Set(), 1); });
throws(TypeError, function () { Map.prototype.size; });
// The constructor adds through the set method it finds, and closes the iterator when that fails.
var calls = 0, closed = 0, saved = Map.prototype.set; Map.prototype.set = function (k, v) { calls++; return saved.call(this, k, v); }; new Map([[1, 2], [3, 4]]); Map.prototype.set = saved; same(calls, 2);
var src = { [Symbol.iterator]: function () { return { next: function () { return { value: 5, done: false }; }, return: function () { closed++; return {}; } }; } };
throws(TypeError, function () { new Map(src); }); same(closed, 1);
if (Map.prototype.getOrInsert) { var gi = new Map([[1, 'a']]); same([gi.getOrInsert(1, 'b'), gi.getOrInsert(2, 'c'), gi.getOrInsertComputed(3, function (k) { return k * 2; }), gi.getOrInsertComputed(3, function () { return 0; }), gi.size], ['a', 'c', 6, 6, 3]); }
same([Map.groupBy([1, 2, 3, 4, 5], function (v) { return v % 2 ? 'odd' : 'even'; }), Object.groupBy('aAb', function (c) { return c.toLowerCase(); }), Object.getPrototypeOf(Object.groupBy([], String))], [new Map([['odd', [1, 3, 5]], ['even', [2, 4]]]), { a: ['a', 'A'], b: ['b'] }, null]);

// Sets.
var s = new Set([3, 1, 3, '3', NaN, NaN, o, o, {}]);
same([s.size, s.has(3), s.has('3'), s.has(NaN), s.has(o), s.has({}), s.add(3) === s, s.size, s.delete(3), s.delete(3), s.size, Array.from(s).slice(0, 3)], [6, true, true, true, true, false, true, 6, true, false, 5, [1, '3', NaN]]);
same([Array.from(new Set('hello')), Array.from(new Set([1, 2]).entries()), Set.prototype.keys === Set.prototype.values, Set.prototype[Symbol.iterator] === Set.prototype.values, String(new Set().values()), new Set(null).size], [['h', 'e', 'l', 'o'], [[1, 1], [2, 2]], true, true, '[object Set Iterator]', 0]);
seen = []; new Set(['a']).forEach(function (v, k, all) { seen.push(v, k, all.size); }); same(seen, ['a', 'a', 1]);
var c = new Set([1, 2]); c.clear(); same([c.size, c.has(1)], [0, false]);
throws(TypeError, function () { new Set(5); });
throws(TypeError, function () { Set.prototype.add.call(new Map(), 1); });
// Sets taken together. The result keeps the order of the first, then of the second.
var a = new Set([1, 2, 3, 4]), b = new Set([6, 4, 2, 5]);
same([a.union(b), a.intersection(b), a.difference(b), a.symmetricDifference(b), b.intersection(a), b.difference(a)], [new Set([1, 2, 3, 4, 6, 5]), new Set([2, 4]), new Set([1, 3]), new Set([1, 3, 6, 5]), new Set([4, 2]), new Set([6, 5])]);
same([a.isSubsetOf(b), new Set([2, 4]).isSubsetOf(a), a.isSupersetOf(new Set([1])), a.isSupersetOf(b), a.isDisjointFrom(b), a.isDisjointFrom(new Set([9])), new Set().isSubsetOf(a), a.isSupersetOf(new Set())], [false, true, true, false, false, true, true, true]);
// Anything with a size, a has and a keys will do for the other side; a plain array will not.
var like = { size: 2, has: function (v) { return v === 1 || v === 9; }, keys: function () { return [1, 9][Symbol.iterator](); } };
same([a.union(like), a.intersection(like), a.difference(like), a.isSupersetOf(like), a.union(new Map([[7, 0]]))], [new Set([1, 2, 3, 4, 9]), new Set([1]), new Set([2, 3, 4]), false, new Set([1, 2, 3, 4, 7])]);
throws(TypeError, function () { a.union([1, 2]); });
throws(TypeError, function () { a.union({ size: NaN, has: function () {}, keys: function () {} }); });
throws(RangeError, function () { a.union({ size: -1, has: function () {}, keys: function () {} }); });
same(a, new Set([1, 2, 3, 4]));

// Weak ones hold objects (and symbols that are not registered) without keeping them.
var wm = new WeakMap([[o, 1]]), ws = new WeakSet([o]), sym = Symbol('s');
same([wm.get(o), wm.has(o), wm.has({}), wm.set(f, 2) === wm, wm.get(f), wm.delete(o), wm.delete(o), wm.has(o), wm.get(1), wm.has('x'), wm.delete(1)], [1, true, false, true, 2, true, false, false, undefined, false, false]);
same([ws.has(o), ws.add(f) === ws, ws.has(f), ws.delete(o), ws.has(o), ws.has(1), ws.delete('x')], [true, true, true, true, false, false, false]);
same([wm.set(sym, 3).get(sym), ws.add(sym).has(sym), 'size' in wm, 'forEach' in ws, Symbol.iterator in wm, Object.prototype.toString.call(wm), Object.prototype.toString.call(ws)], [3, true, false, false, false, '[object WeakMap]', '[object WeakSet]']);
throws(TypeError, function () { wm.set(1, 1); });
throws(TypeError, function () { wm.set('key', 1); });
throws(TypeError, function () { wm.set(Symbol.for('registered'), 1); });
throws(TypeError, function () { ws.add(null); });
throws(TypeError, function () { new WeakMap([[1, 2]]); });
throws(TypeError, function () { WeakSet(); });
if (WeakMap.prototype.getOrInsert) same([wm.getOrInsert(o, 7), wm.getOrInsert(o, 8), wm.getOrInsertComputed(f, function () { return 9; })], [7, 7, 2]);
var ref = new WeakRef(o); same([ref.deref() === o, Object.prototype.toString.call(ref), new WeakRef(sym).deref() === sym], [true, '[object WeakRef]', true]);
throws(TypeError, function () { new WeakRef(1); });
throws(TypeError, function () { WeakRef(o); });
var reg = new FinalizationRegistry(function () {}), token = {};
same([reg.register(o, 'held', token), reg.unregister(token), reg.unregister(token), reg.register({}, 1), Object.prototype.toString.call(reg)], [undefined, true, false, undefined, '[object FinalizationRegistry]']);
throws(TypeError, function () { reg.register(o, o); });
throws(TypeError, function () { reg.register(1, 2); });
throws(TypeError, function () { reg.unregister(1); });
throws(TypeError, function () { new FinalizationRegistry(1); });
// Kinds made from these kinds.
class Tally extends Map { add(k) { return this.set(k, (this.get(k) || 0) + 1); } }
var t = new Tally(); t.add('a').add('a').add('b');
same([t instanceof Map, t.get('a'), t.size, Object.prototype.toString.call(t), Map[Symbol.species] === Map, Set[Symbol.species] === Set], [true, 2, 2, '[object Map]', true, true]);
