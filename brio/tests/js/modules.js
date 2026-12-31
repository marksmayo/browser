// Modules: what they give each other, the order they run in, and what goes wrong with them.
const log = [];
globalThis.order = [];
var done = () => same(log, ['reached']);
(async () => {
  const kind = async p => { try { await p; return 'nothing'; } catch (e) { return e.constructor.name; } };

  // What a module exports, seen as an object: its names in order, and nothing about it to be changed.
  const ns = await import('./other.mjs');
  same(Reflect.ownKeys(ns), ['bump', 'default', 'live', Symbol.toStringTag]);
  same([ns[Symbol.toStringTag], Object.getPrototypeOf(ns), Object.isExtensible(ns), Object.isSealed(ns), Object.isFrozen(ns)], ['Module', null, false, true, false]);
  same(Object.getOwnPropertyDescriptor(ns, 'live'), { value: 1, writable: true, enumerable: true, configurable: false });
  same(Object.getOwnPropertyDescriptor(ns, Symbol.toStringTag), { value: 'Module', writable: false, enumerable: false, configurable: false });
  same(Object.getOwnPropertyDescriptor(ns, 'nothing'), undefined);
  same([Reflect.set(ns, 'live', 9), Reflect.set(ns, 'nothing', 9), Reflect.deleteProperty(ns, 'live'), Reflect.deleteProperty(ns, 'nothing')], [false, false, false, true]);
  same([Reflect.preventExtensions(ns), Reflect.setPrototypeOf(ns, null), Reflect.setPrototypeOf(ns, {})], [true, true, false]);
  throws(TypeError, () => { 'use strict'; ns.live = 9; });
  throws(TypeError, () => { 'use strict'; delete ns.live; });
  same(['live' in ns, 'nothing' in ns, Symbol.toStringTag in ns, ns.nothing], [true, false, true, undefined]);
  // It may be defined again only as what it is already.
  same([{ value: 1 }, {}, { value: 1, writable: true, enumerable: true, configurable: false }].map(d => Reflect.defineProperty(ns, 'live', d)), [true, true, true]);
  same([{ value: 2 }, { writable: false }, { enumerable: false }, { configurable: true }, { get() {} }].map(d => Reflect.defineProperty(ns, 'live', d)), [false, false, false, false, false]);
  same(Reflect.defineProperty(ns, 'nothing', { value: 1 }), false);
  // What it shows is what the module has now, not what it had.
  ns.bump();
  same([ns.live, ns === await import('./other.mjs')], [2, true]);

  // Two modules that need each other: the second to be asked for runs first, and finds the first not ready.
  const a = await import('./mods/cycle-a.mjs');
  same(a.sawEarly, 'ReferenceError; ReferenceError; hoisted; ReferenceError; true; false; B,a,early,sawEarly,seeA');
  same([a.a, a.seeA(), a.B.fromB === a.sawEarly, a.B.seeA === a.seeA], ['a ready', 'a ready', true, true]);

  // Everything of another module passed on: but not its default, nor a name two of them give different things for.
  const s = await import('./mods/stars.mjs');
  same(Object.keys(s), ['default', 'one', 'oneDefault', 'onlyOne', 'onlyTwo', 'renamed', 'same', 'shared']);
  same([s.default, s.oneDefault, s.renamed, s.same, s.clash, s.one.clash, s.one.default], ['default of two', 'default of one', 1, 'base', undefined, 'one', 'default of one']);
  same(Object.keys(s.one), ['clash', 'default', 'onlyOne', 'same', 'shared']);
  same(globalThis.baseRuns, 1);
  same(await kind(import('./mods/wants-clash.mjs')), 'SyntaxError');
  same(await kind(import('./mods/wants-missing.mjs')), 'SyntaxError');
  same(await kind(import('./mods/exports-missing.mjs')), 'SyntaxError');
  same(await kind(import('./mods/broken.mjs')), 'SyntaxError');
  same(await kind(import('./mods/nowhere.mjs')), 'TypeError');
  same(order, []);

  // A module that waits holds up those that need it, and no others.
  await import('./mods/after-slow.mjs');
  same(order, ['slow starts', 'quick', 'slow ends', 'after slow']);

  // One that throws does so once, and everything that needs it fails with what it threw.
  let first, second, own;
  try { await import('./mods/needs-throws.mjs'); } catch (e) { first = e; }
  try { await import('./mods/needs-throws.mjs'); } catch (e) { second = e; }
  try { await import('./mods/throws.mjs'); } catch (e) { own = e; }
  same([first instanceof RangeError, first.message, first === second, first === own, globalThis.throwsRuns, order.length], [true, 'thrown while loading', true, true, 1, 4]);

  // What is said of an import besides its name.
  const json = await import('./data.json', { with: { type: 'json' } });
  same([Object.keys(json), json.default.k], [['default'], [1, 2]]);
  same(await kind(import('./mods/bad.json', { with: { type: 'json' } })), 'SyntaxError');
  same(await kind(import('./other.mjs', 5)), 'TypeError');
  same(await kind(import('./other.mjs', { with: 5 })), 'TypeError');
  same(await kind(import('./data.json', { with: { type: 5 } })), 'TypeError');
  same(await kind(import('./data.json', { with: { type: 'css' } })), 'TypeError');
  same([await import('./other.mjs', undefined), await import('./other.mjs', {}), await import('./other.mjs', { with: undefined }), await import({ toString() { return './other.mjs'; } })].map(m => m === ns), [true, true, true, true]);
  same(await kind(import({ toString() { throw new RangeError('no name'); } })), 'RangeError');
  same(await kind(import('./other.mjs', { get with() { throw new EvalError('no'); } })), 'EvalError');

  // What a module knows of itself.
  const m = await import('./mods/meta.mjs');
  same([m.proto, m.same, m.url.endsWith('meta.mjs'), m.there.endsWith('quick.mjs')], [null, true, true, true]);
  log.push('reached');
})().catch(e => log.push(String(e && e.stack || e)));
