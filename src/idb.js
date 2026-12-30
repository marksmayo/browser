// IndexedDB (https://w3c.github.io/IndexedDB/). `idb.rs` keeps the records; here are the objects,
// the keys, and the order in which things happen.
(function (g) {
  'use strict';
  const { N, def, addTimer, dispatch, handlerProp, EventTarget, Event, Blob, File, fail, expose, pack, unpack, ports } = g.__inner;
  const { DOMException } = g;
  const KEY = {};
  const secret = (k) => { if (k !== KEY) throw new TypeError('Illegal constructor'); };
  const error = (name, message) => new DOMException(message, name);
  // What an object keeps to itself is in its `_`.
  const put = (o, state) => { def(o, '_', state); return o; };
  const need = (args, n) => { if (args.length < n) throw new TypeError(n + ' argument' + (n > 1 ? 's' : '') + ' needed'); };

  // ---------------------------------------------------------------- keys
  // A key as a text, so that texts compare the way keys do: numbers, dates, strings, bytes, arrays.
  const f64 = new Float64Array(1), u16 = new Uint16Array(f64.buffer);
  const NUMBER = '\x10', DATE = '\x20', TEXT = '\x30', BYTES = '\x40', LIST = '\x50';
  const ofNumber = (n) => {
    f64[0] = n + 0;
    const f = u16[3] & 0x8000 ? 0xffff : 0;
    return String.fromCharCode(f ? u16[3] ^ f : u16[3] | 0x8000, u16[2] ^ f, u16[1] ^ f, u16[0] ^ f);
  };
  const toNumber = (s, at) => {
    const a = s.charCodeAt(at), f = a & 0x8000 ? 0 : 0xffff;
    u16[3] = f ? a ^ f : a & 0x7fff;
    for (let i = 1; i < 4; i++) u16[3 - i] = s.charCodeAt(at + i) ^ f;
    return f64[0];
  };
  const isBytes = (v) => v instanceof ArrayBuffer || ArrayBuffer.isView(v);
  // Answers null if the value cannot be a key.
  function encode(v, seen) {
    if (typeof v === 'number') return v !== v ? null : NUMBER + ofNumber(v);
    if (typeof v === 'string') return TEXT + (/[\0\x01]/.test(v) ? v.replace(/[\0\x01]/g, (c) => (c === '\0' ? '\x01\x01' : '\x01\x02')) : v) + '\0';
    if (typeof v !== 'object' || v === null) return null;
    if (v instanceof Date) { const t = +v; return t !== t ? null : DATE + ofNumber(t); }
    if (isBytes(v)) {
      const b = v instanceof ArrayBuffer ? v : v.buffer;
      if (b.detached) return null;
      let out = BYTES;
      for (const x of v instanceof ArrayBuffer ? new Uint8Array(v) : new Uint8Array(b, v.byteOffset, v.byteLength)) out += String.fromCharCode(x + 1);
      return out + '\0';
    }
    if (!Array.isArray(v) || (seen && seen.includes(v))) return null;
    seen = seen ? [...seen, v] : [v];
    let out = LIST;
    for (let i = 0, n = v.length; i < n; i++) {
      if (!Object.hasOwn(v, i)) return null;
      const k = encode(v[i], seen);
      if (k === null) return null;
      out += k;
    }
    return out + '\0';
  }
  let at = 0;
  function read(s) {
    const kind = s[at++];
    if (kind === NUMBER || kind === DATE) { const n = toNumber(s, at); at += 4; return kind === DATE ? new Date(n) : n; }
    if (kind === LIST) { const out = []; while (s[at] !== '\0') own(out, out.length, read(s)); at++; return out; }
    const end = s.indexOf('\0', at), t = s.slice(at, end);
    at = end + 1;
    if (kind === TEXT) return t.includes('\x01') ? t.replace(/\x01([\x01\x02])/g, (_, c) => (c === '\x01' ? '\0' : '\x01')) : t;
    return Uint8Array.from(t, (c) => c.charCodeAt(0) - 1).buffer;
  }
  // Whatever setters pages have put on the prototypes.
  const own = (o, k, value) => Object.defineProperty(o, k, { value, writable: true, enumerable: true, configurable: true });
  const decode = (s) => { at = 0; return read(s); };
  const keyOf = (v) => { const k = encode(v); if (k === null) fail('DataError', 'not a valid key'); return k; };

  // ---------------------------------------------------------------- key paths
  const PATH = /^[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*(\.[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*)*$/u;
  const pathOf = (p) => {
    const good = (s) => s === '' || PATH.test(s);
    if (p !== null && typeof p === 'object' && typeof p[Symbol.iterator] === 'function') {
      p = Array.from(p, String);
      if (!p.length || !p.every(good)) fail('SyntaxError', 'not a valid key path');
      return p;
    }
    p = String(p);
    if (!good(p)) fail('SyntaxError', 'not a valid key path: ' + p);
    return p;
  };
  // What is at the path, or undefined.
  function reach(value, path) {
    if (typeof path !== 'string') {
      const out = [];
      for (const p of path) { const v = reach(value, p); if (v === undefined) return undefined; out.push(v); }
      return out;
    }
    if (path === '') return value;
    for (const k of path.split('.')) {
      if (typeof value === 'string' && k === 'length') value = value.length;
      else if (Array.isArray(value) && k === 'length') value = value.length;
      else if (value instanceof Blob && (k === 'size' || k === 'type')) value = value[k];
      else if (value instanceof File && (k === 'name' || k === 'lastModified')) value = value[k];
      else if (value !== null && typeof value === 'object' && Object.hasOwn(value, k)) value = value[k];
      else return undefined;
    }
    return value;
  }
  // Could a key be put there?
  function placeable(value, path) {
    const steps = path.split('.');
    for (let i = 0; i < steps.length; i++) {
      if (value === null || typeof value !== 'object') return false;
      if (i === steps.length - 1 || !Object.hasOwn(value, steps[i])) return true;
      value = value[steps[i]];
    }
  }
  function place(value, path, key) {
    const steps = path.split('.'), last = steps.pop();
    for (const k of steps) { if (!Object.hasOwn(value, k)) own(value, k, {}); value = value[k]; }
    own(value, last, key);
  }
  // The keys an index has a value under.
  function keysFor(x, value) {
    const v = reach(value, x.path);
    if (v === undefined) return [];
    if (x.multi && Array.isArray(v)) return [...new Set(v.map((e) => encode(e)).filter((k) => k !== null))];
    const k = encode(v);
    return k === null ? [] : [k];
  }

  class DOMStringList {
    constructor(k, list) { secret(k); list.forEach((s, i) => { this[i] = s; }); def(this, '_n', list.length); }
    get length() { return this._n; }
    item(i) { need(arguments, 1); const v = this[i >>> 0]; return v === undefined ? null : v; }
    contains(s) { need(arguments, 1); s = String(s); for (let i = 0; i < this._n; i++) if (this[i] === s) return true; return false; }
    [Symbol.iterator]() { return Array.prototype[Symbol.iterator].call(this); }
  }
  const byUnits = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
  const names = (list) => new DOMStringList(KEY, [...new Set(list)].sort(byUnits));

  // ---------------------------------------------------------------- ranges
  class IDBKeyRange {
    constructor(k, lower, upper, lowerOpen, upperOpen) { secret(k); put(this, { lower, upper, lowerOpen, upperOpen }); }
    get lower() { return this._.lower === undefined ? undefined : decode(this._.lower); }
    get upper() { return this._.upper === undefined ? undefined : decode(this._.upper); }
    get lowerOpen() { return this._.lowerOpen; }
    get upperOpen() { return this._.upperOpen; }
    includes(key) { need(arguments, 1); const k = keyOf(key), [a, , b] = spanOf(this); return k >= a && (b === null || k < b); }
    static only(v) { need(arguments, 1); const k = keyOf(v); return new IDBKeyRange(KEY, k, k, false, false); }
    static lowerBound(v, open) { need(arguments, 1); return new IDBKeyRange(KEY, keyOf(v), undefined, !!open, true); }
    static upperBound(v, open) { need(arguments, 1); return new IDBKeyRange(KEY, undefined, keyOf(v), true, !!open); }
    static bound(a, b, lowerOpen, upperOpen) {
      need(arguments, 2);
      const x = keyOf(a), y = keyOf(b);
      if (x > y || (x === y && (lowerOpen || upperOpen))) fail('DataError', 'the range would have nothing in it');
      return new IDBKeyRange(KEY, x, y, !!lowerOpen, !!upperOpen);
    }
  }
  // [from, , up to but without, ]: no key begins with another, so what comes right after one is it and a zero.
  const spanOf = (r) => { const { lower: a, upper: b, lowerOpen, upperOpen } = r._; return [a === undefined ? '' : lowerOpen ? a + '\0' : a, '', b === undefined ? null : upperOpen ? b : b + '\0', '']; };
  const ALL = ['', '', null, ''];
  const query = (q, needed) => {
    if (q instanceof IDBKeyRange) return spanOf(q);
    if (q === undefined || q === null) { if (needed) fail('DataError', 'no key or range given'); return ALL; }
    const k = keyOf(q);
    return [k, '', k + '\0', ''];
  };

  // ---------------------------------------------------------------- requests
  class IDBVersionChangeEvent extends Event {
    constructor(type, init) { super(type, init); init = init || {}; put(this, { from: +init.oldVersion || 0, to: init.newVersion === undefined || init.newVersion === null ? null : +init.newVersion }); }
    get oldVersion() { return this._.from; }
    get newVersion() { return this._.to; }
  }
  class IDBRequest extends EventTarget {
    constructor(k, source, tx) { super(); secret(k); put(this, { source, tx, done: false, result: undefined, error: null, run: null }); if (tx) def(this, '_up', tx); }
    get result() { if (!this._.done) fail('InvalidStateError', 'the request is not finished'); return this._.result; }
    get error() { if (!this._.done) fail('InvalidStateError', 'the request is not finished'); return this._.error; }
    get source() { return this._.source; }
    get transaction() { return this._.tx; }
    get readyState() { return this._.done ? 'done' : 'pending'; }
  }
  handlerProp(IDBRequest, ['success', 'error']);
  class IDBOpenDBRequest extends IDBRequest {}
  handlerProp(IDBOpenDBRequest, ['blocked', 'upgradeneeded']);
  const settle = (r, result, wrong) => { r._.done = true; r._.result = wrong ? undefined : result; r._.error = wrong || null; };

  // ---------------------------------------------------------------- transactions
  const waiting = new Set();
  // Those just made take requests until what made them has returned.
  let fresh = [];
  g.__inner.after(() => { if (fresh.length) { for (const tx of fresh) tx._.active = false; fresh = []; } });
  class IDBTransaction extends EventTarget {
    constructor(k, db, mode, stores, how) {
      super(); secret(k);
      put(this, { db, mode, stores, how, id: N.dbBegin(db._.id, mode !== 'readonly', ...(mode === 'versionchange' ? [] : stores.map((s) => s.id))), active: true, begun: false, over: false, ending: false, queue: [], error: null, handles: new Map(), asked: 0, undo: null });
      def(this, '_up', db);
      db._.txs.add(this);
      waiting.add(this);
      fresh.push(this);
      ask(this, 0);
    }
    get mode() { return this._.mode; }
    get db() { return this._.db; }
    get durability() { return this._.how; }
    get error() { return this._.error; }
    get objectStoreNames() { return this._.mode === 'versionchange' ? this._.db.objectStoreNames : names(this._.stores.map((s) => s.name)); }
    objectStore(name) {
      need(arguments, 1);
      if (this._.over) fail('InvalidStateError', 'the transaction is over');
      name = String(name);
      const s = (this._.mode === 'versionchange' ? this._.db._.stores : this._.stores).find((x) => x.name === name);
      if (!s) fail('NotFoundError', 'the transaction has no store of the name ' + name);
      return handle(this, s);
    }
    commit() {
      if (!this._.active) fail('InvalidStateError', 'the transaction is not active');
      this._.active = false; this._.ending = true;
      ask(this, 0);
    }
    abort() {
      if (this._.over || this._.ending) fail('InvalidStateError', 'the transaction is over');
      undo(this, null);
    }
  }
  handlerProp(IDBTransaction, ['complete', 'abort', 'error']);
  const handle = (tx, s) => { let h = tx._.handles.get(s); if (!h) tx._.handles.set(s, h = new IDBObjectStore(KEY, tx, s)); return h; };
  // See to a transaction soon; asking again before then changes nothing.
  function ask(tx, ms) {
    const n = ++tx._.asked;
    addTimer(() => { if (tx._.asked === n) step(tx); }, ms, [], false);
  }
  // Tell a listener, in a time in which the transaction takes requests, and see to what it throws.
  function tell(tx, target, ev) {
    tx._.active = !tx._.ending;
    dispatch(target, ev);
    N.jobs();
    tx._.active = false;
    if (ev._threw && !tx._.over && !tx._.ending) undo(tx, error('AbortError', 'an event handler threw an error'));
  }
  function step(tx) {
    const t = tx._;
    if (t.over) return;
    t.active = false;
    if (!t.begun) {
      // Pages elsewhere may be in the way: they do not say when they are done.
      if (!N.dbReady(t.id)) { t.held = true; ask(tx, 10); return; }
      t.begun = true;
      waiting.delete(tx);
      if (t.start) { t.start(); if (t.over) return; }
    }
    const began = N.now();
    while (t.queue.length) {
      if (N.now() - began > 8) { ask(tx, 0); return; }
      const r = t.queue.shift();
      // Changes to stores and indexes are nobody's requests.
      if (typeof r === 'function') { try { r(); } catch (e) { undo(tx, e); return; } continue; }
      let wrong = null, result;
      try { result = r._.run(); } catch (e) { wrong = e; }
      settle(r, result, wrong);
      const ev = new Event(wrong ? 'error' : 'success', wrong ? { bubbles: true, cancelable: true } : {});
      tell(tx, r, ev);
      if (t.over) return;
      if (wrong && !ev.defaultPrevented) { undo(tx, wrong); return; }
    }
    const wrong = N.dbEnd(t.id, true, t.how === 'strict');
    if (wrong !== null) { undo(tx, error('UnknownError', wrong)); return; }
    finish(tx);
    if (t.mode === 'versionchange') t.db._.upgrade = null;
    dispatch(tx, new Event('complete'));
    if (t.after) t.after(true);
  }
  function finish(tx) {
    const t = tx._;
    t.over = true; t.active = false;
    waiting.delete(tx);
    t.db._.txs.delete(tx);
    if (t.db._.closing) shut(t.db);
    // Those that waited for this one can start now.
    for (const w of waiting) if (w._.held) ask(w, 0);
    wake();
  }
  // The transaction fails: nothing of what it did remains.
  function undo(tx, why) {
    const t = tx._;
    N.dbEnd(t.id, false, false);
    t.error = why;
    const left = t.queue.splice(0).filter((r) => typeof r !== 'function');
    if (t.undo) t.undo();
    if (t.mode === 'versionchange') t.db._.closing = true;
    finish(tx);
    addTimer(() => {
      for (const r of left) { settle(r, undefined, error('AbortError', 'the transaction was aborted')); dispatch(r, new Event('error', { bubbles: true, cancelable: true })); }
      if (t.mode === 'versionchange') t.db._.upgrade = null;
      dispatch(tx, new Event('abort', { bubbles: true }));
      if (t.after) t.after(false);
    }, 0, [], false);
  }
  const request = (tx, source, run) => { const r = new IDBRequest(KEY, source, tx); r._.run = run; tx._.queue.push(r); return r; };
  const live = (tx) => { if (!tx._.active) fail('TransactionInactiveError', 'the transaction is not active'); };

  // ---------------------------------------------------------------- stores and indexes
  // What stores and indexes have in common: looking things up. `_.s` is the store, `_.x` the index.
  const usable = (o) => {
    const { s, x, tx } = o._;
    if (s.gone || (x && x.gone)) fail('InvalidStateError', 'it has been deleted');
    live(tx);
  };
  const value = (v) => unpack(v[0], v[1])[0];
  const walk = (o, span, back, once, values, most) => N.dbWalk(o._.tx._.id, o._.s.id, o._.x ? o._.x.id : 0, ...span, back, once, values, most);
  const whole = (n) => {
    if (n === undefined) return 4294967295;
    n = Number(n);
    if (!Number.isFinite(n) || (n = Math.trunc(n)) < 0 || n > 4294967295) throw new TypeError('not a valid count');
    return n || 4294967295;
  };
  const DIRECTIONS = ['next', 'nextunique', 'prev', 'prevunique'];
  const direction = (d) => { d = d === undefined ? 'next' : String(d); if (!DIRECTIONS.includes(d)) throw new TypeError('not a direction: ' + d); return d; };
  const lookups = {
    get(q) { need(arguments, 1); usable(this); const span = query(q, true); return request(this._.tx, this, () => { const f = walk(this, span, false, false, true, 1); return f.length ? value(f[2]) : undefined; }); },
    getKey(q) { need(arguments, 1); usable(this); const span = query(q, true); return request(this._.tx, this, () => { const f = walk(this, span, false, false, false, 1); return f.length ? decode(f[1]) : undefined; }); },
    getAll(q, count) { return many(this, q, count, true, (k, own, v) => value(v)); },
    getAllKeys(q, count) { return many(this, q, count, false, (k, own) => decode(own)); },
    getAllRecords(opts) { return many(this, Object.assign({ query: null }, opts), undefined, true, (k, own, v) => new IDBRecord(KEY, k, own, v)); },
    count(q) { usable(this); const span = query(q, false); return request(this._.tx, this, () => N.dbCount(this._.tx._.id, this._.s.id, this._.x ? this._.x.id : 0, ...span)); },
    openCursor(q, dir) { return look(this, q, dir, IDBCursorWithValue); },
    openKeyCursor(q, dir) { return look(this, q, dir, IDBCursor); },
  };
  function many(o, q, count, values, make) {
    usable(o);
    let dir = 'next';
    // The newer way: one object that says it all.
    if (q !== null && typeof q === 'object' && !(q instanceof IDBKeyRange) && !(q instanceof Date) && !isBytes(q) && !Array.isArray(q)) { count = q.count; dir = direction(q.direction); q = q.query; }
    const span = query(q, false);
    count = whole(count);
    return request(o._.tx, o, () => { const f = walk(o, span, dir[0] === 'p', dir.endsWith('unique'), values, count), out = []; for (let i = 0; i < f.length; i += 3) out.push(make(f[i], f[i + 1], f[i + 2])); return out; });
  }
  function look(o, q, dir, Kind) {
    usable(o);
    const span = query(q, false);
    dir = direction(dir);
    const c = new Kind(KEY, o, dir, span), r = request(o._.tx, o, () => advance(c, 1));
    c._.request = r;
    return r;
  }
  const mixin = (cls) => { for (const k of Object.keys(lookups)) Object.defineProperty(cls.prototype, k, { value: lookups[k], writable: true, enumerable: true, configurable: true }); };
  // Names can only be changed while the version changes.
  const upgrading = (tx) => { if (tx._.mode !== 'versionchange') fail('InvalidStateError', 'only while the version changes'); live(tx); };
  const change = (tx, ...args) => tx._.queue.push(() => N.dbChange(tx._.id, ...args));

  class IDBObjectStore {
    constructor(k, tx, s) { secret(k); put(this, { tx, s, x: null, handles: new Map() }); }
    get name() { return this._.s.name; }
    set name(to) {
      to = String(to);
      const { tx, s } = this._;
      if (s.gone) fail('InvalidStateError', 'the store has been deleted');
      upgrading(tx);
      if (to === s.name) return;
      if (tx._.db._.stores.some((o) => o.name === to)) fail('ConstraintError', 'there is a store of that name');
      s.name = to;
      change(tx, 'rename', s.id, 0, JSON.stringify(to));
    }
    get keyPath() { const p = this._.s.path; return p === null || typeof p === 'string' ? p : this._.path || (this._.path = [...p]); }
    get autoIncrement() { return this._.s.auto; }
    get transaction() { return this._.tx; }
    get indexNames() { return names(this._.s.gone ? [] : this._.s.indexes.map((x) => x.name)); }
    put(v, key) { need(arguments, 1); return write(this, this, v, key, arguments.length > 1 && key !== undefined, false); }
    add(v, key) { need(arguments, 1); return write(this, this, v, key, arguments.length > 1 && key !== undefined, true); }
    delete(q) { need(arguments, 1); writable(this); const span = query(q, true); return request(this._.tx, this, () => N.dbDelete(this._.tx._.id, this._.s.id, ...span)); }
    clear() { writable(this); return request(this._.tx, this, () => N.dbChange(this._.tx._.id, 'clear', this._.s.id)); }
    index(name) {
      need(arguments, 1);
      const { tx, s } = this._;
      if (s.gone || tx._.over) fail('InvalidStateError', s.gone ? 'the store has been deleted' : 'the transaction is over');
      name = String(name);
      const x = s.indexes.find((i) => i.name === name);
      if (!x) fail('NotFoundError', 'the store has no index of the name ' + name);
      return this._index(x);
    }
    createIndex(name, path, opts) {
      need(arguments, 2);
      const { tx, s } = this._;
      name = String(name); opts = opts || {};
      const unique = !!opts.unique, multi = !!opts.multiEntry;
      if (tx._.mode !== 'versionchange' || s.gone) fail('InvalidStateError', s.gone ? 'the store has been deleted' : 'only while the version changes');
      live(tx);
      if (s.indexes.some((x) => x.name === name)) fail('ConstraintError', 'there is an index of that name');
      path = pathOf(path);
      if (multi && typeof path !== 'string') fail('InvalidAccessError', 'an index with several keys for a record cannot have a list for its path');
      const x = { id: ++tx._.db._.last, name, path, unique, multi, gone: false };
      s.indexes.push(x);
      tx._.queue.push(() => {
        N.dbChange(tx._.id, 'index', s.id, x.id, JSON.stringify(name), JSON.stringify(path), unique, multi);
        s.made.push(x);
        // Records that are there already.
        let from = '';
        for (;;) {
          const f = N.dbWalk(tx._.id, s.id, 0, from, '', null, '', false, false, true, 256);
          for (let i = 0; i < f.length; i += 3) for (const k of keysFor(x, value(f[i + 2]))) if (!N.dbEntry(tx._.id, s.id, x.id, k, f[i])) throw error('ConstraintError', 'two records have the same key in the index ' + name);
          if (f.length < 768) return;
          from = f[f.length - 3] + '\0';
        }
      });
      return this._index(x);
    }
    deleteIndex(name) {
      need(arguments, 1);
      const { tx, s } = this._;
      if (tx._.mode !== 'versionchange' || s.gone) fail('InvalidStateError', s.gone ? 'the store has been deleted' : 'only while the version changes');
      live(tx);
      name = String(name);
      const i = s.indexes.findIndex((x) => x.name === name);
      if (i < 0) fail('NotFoundError', 'the store has no index of the name ' + name);
      const [x] = s.indexes.splice(i, 1);
      x.gone = true;
      tx._.queue.push(() => { s.made = s.made.filter((o) => o !== x); N.dbChange(tx._.id, 'unindex', s.id, x.id); });
    }
  }
  def(IDBObjectStore.prototype, '_index', function (x) { let h = this._.handles.get(x); if (!h) this._.handles.set(x, h = new IDBIndex(KEY, this, x)); return h; });
  mixin(IDBObjectStore);
  class IDBIndex {
    constructor(k, store, x) { secret(k); put(this, { tx: store._.tx, s: store._.s, x, store }); }
    get name() { return this._.x.name; }
    set name(to) {
      to = String(to);
      const { tx, s, x } = this._;
      if (s.gone || x.gone) fail('InvalidStateError', 'the index has been deleted');
      upgrading(tx);
      if (to === x.name) return;
      if (s.indexes.some((o) => o.name === to)) fail('ConstraintError', 'there is an index of that name');
      x.name = to;
      change(tx, 'rename', s.id, x.id, JSON.stringify(to));
    }
    get objectStore() { return this._.store; }
    get keyPath() { const p = this._.x.path; return typeof p === 'string' ? p : this._.path || (this._.path = [...p]); }
    get multiEntry() { return this._.x.multi; }
    get unique() { return this._.x.unique; }
  }
  mixin(IDBIndex);
  const writable = (o) => { usable(o); if (o._.tx._.mode === 'readonly') fail('ReadOnlyError', 'the transaction only reads'); };
  function write(store, source, v, key, given, fresh, own) {
    const { tx, s } = store._, inline = s.path !== null;
    if (!own) writable(store);
    if (given && inline) fail('DataError', 'the store takes its keys from the values');
    if (!given && !inline && !s.auto) fail('DataError', 'the store needs a key');
    let k = given ? own || keyOf(key) : null, generate = !given && !inline;
    // Getters of the value cannot use the transaction.
    tx._.active = false;
    let packed;
    try { packed = pack(v, []); } finally { tx._.active = true; }
    if (packed.length > 1) packed = packed.map((b) => (typeof b === 'string' ? b : b.slice(0)));
    let copy;
    const same = () => copy || (copy = [unpack(packed[0], packed.slice(1))[0]]);
    if (inline) {
      const there = reach(same()[0], s.path);
      if (there !== undefined) k = keyOf(there);
      else if (!s.auto || own) fail('DataError', 'the value has no key at ' + s.path);
      else { if (!placeable(copy[0], s.path)) fail('DataError', 'the value has no place for a key'); generate = true; }
      if (own && k !== own) fail('DataError', 'the key would change');
    }
    return request(tx, source, () => {
      if (generate) {
        const n = N.dbNext(tx._.id, s.id);
        if (!n) throw error('ConstraintError', 'the store has run out of keys');
        k = encode(n);
        if (inline) { place(same()[0], s.path, n); packed = pack(copy[0], []); }
      }
      const entries = [];
      for (const x of s.made) for (const e of keysFor(x, same()[0])) entries.push(x.id, e);
      if (!N.dbPut(tx._.id, s.id, k, fresh, entries, ...packed)) throw error('ConstraintError', 'there is a record with that key, or with the same key in a unique index');
      if (s.auto && k[0] === NUMBER) N.dbBump(tx._.id, s.id, toNumber(k, 1));
      copy = null;
      return decode(k);
    });
  }

  // ---------------------------------------------------------------- cursors
  class IDBRecord {
    constructor(k, key, own, v) { secret(k); put(this, { key, own, v }); }
    get key() { const t = this._; return t.k === undefined ? (t.k = decode(t.key)) : t.k; }
    get primaryKey() { const t = this._; return t.p === undefined ? (t.p = decode(t.own)) : t.p; }
    get value() { const t = this._; if (!t.read) { t.read = true; t.v = value(t.v); } return t.v; }
  }
  class IDBCursor {
    constructor(k, source, dir, span) { secret(k); put(this, { source, dir, span: span.slice(), at: null, own: null, v: null, got: false, request: null, k: undefined, p: undefined }); }
    get source() { return this._.source; }
    get direction() { return this._.dir; }
    get request() { return this._.request; }
    get key() { const t = this._; return t.at === null ? undefined : t.k === undefined ? (t.k = decode(t.at)) : t.k; }
    get primaryKey() { const t = this._; return t.own === null ? undefined : t.p === undefined ? (t.p = decode(t.own)) : t.p; }
    advance(n) {
      need(arguments, 1);
      n = Number(n);
      if (!Number.isFinite(n) || (n = Math.trunc(n)) < 1 || n > 4294967295) throw new TypeError('not a valid count');
      moving(this);
      go(this, n);
    }
    continue(key) {
      moving(this);
      if (key !== undefined) {
        const k = keyOf(key), { at: now, span, dir } = this._, back = dir[0] === 'p';
        if (back ? k >= now : k <= now) fail('DataError', 'the cursor is past that key');
        if (back) this._.to = [k + '\0', '']; else this._.to = [k, ''];
      }
      go(this, 1);
    }
    continuePrimaryKey(key, own) {
      need(arguments, 2);
      const t = this._;
      live(t.source._.tx);
      usable(t.source);
      if (!t.source._.x || t.dir.endsWith('unique')) fail('InvalidAccessError', 'only for cursors of an index that go to every record');
      if (!t.got) fail('InvalidStateError', 'the cursor is on its way, or at its end');
      const k = keyOf(key), p = keyOf(own), back = t.dir === 'prev', c = byUnits(k, t.at) || byUnits(p, t.own);
      if (back ? c >= 0 : c <= 0) fail('DataError', 'the cursor is past that key');
      t.to = back ? [k, p + '\0'] : [k, p];
      go(this, 1);
    }
    update(v) {
      need(arguments, 1);
      const t = this._;
      changing(this);
      const s = t.source._.s;
      return write(t.source._.x ? t.source._.store : t.source, this, v, undefined, s.path === null, false, t.own);
    }
    delete() {
      changing(this);
      const { source: { _: { tx, s } }, own } = this._;
      return request(tx, this, () => N.dbDelete(tx._.id, s.id, own, '', own + '\0', ''));
    }
  }
  class IDBCursorWithValue extends IDBCursor {
    get value() { const t = this._; if (t.v !== null && !t.read) { t.read = true; t.v = value(t.v); } return t.v === null ? undefined : t.v; }
  }
  const moving = (c) => { live(c._.source._.tx); usable(c._.source); if (!c._.got) fail('InvalidStateError', 'the cursor is on its way, or at its end'); };
  const changing = (c) => { live(c._.source._.tx); writable(c._.source); if (!c._.got || !(c instanceof IDBCursorWithValue)) fail('InvalidStateError', 'the cursor is at no record it could change'); };
  // The same request says again when the cursor has arrived.
  function go(c, n) {
    const t = c._, r = t.request;
    t.got = false;
    r._.done = false;
    r._.run = () => advance(c, n);
    t.source._.tx._.queue.push(r);
  }
  function advance(c, n) {
    const t = c._, back = t.dir[0] === 'p', once = t.dir.endsWith('unique'), s = t.span;
    if (t.at !== null) {
      // On from where it is, or from where it is sent if that is further.
      const x = !!t.source._.x;
      let next = back ? [t.at, once || !x ? '' : t.own] : once || !x ? [t.at + '\0', ''] : [t.at, t.own + '\0'];
      if (t.to) { const o = byUnits(t.to[0], next[0]) || byUnits(t.to[1], next[1]); if (back ? o < 0 : o > 0) next = t.to; t.to = null; }
      if (back) { s[2] = next[0]; s[3] = next[1]; } else { s[0] = next[0]; s[1] = next[1]; }
    }
    const f = walk(t.source, s, back, once, c instanceof IDBCursorWithValue, n);
    t.k = t.p = undefined; t.read = false;
    if (f.length < n * 3) { t.at = t.own = t.v = null; return null; }
    [t.at, t.own, t.v] = f.slice(-3);
    t.got = true;
    return c;
  }

  // ---------------------------------------------------------------- databases
  // Those open here, by connection. Others hear of it through a port if one is in their way.
  const here = new Map();
  let port = 0;
  const changes = (db, from, to) => { if (!db._.closing) dispatch(db, new IDBVersionChangeEvent('versionchange', { oldVersion: from, newVersion: to })); };
  const listen = () => {
    if (!port) {
      port = N.portPair()[0];
      ports.set(port, { _take(text) { const [id, from, to] = JSON.parse(text), db = here.get(id); if (db) changes(db, from, to); } });
      N.portHere(port);
    }
    return port;
  };
  class IDBDatabase extends EventTarget {
    constructor(k, id, name, version) {
      super(); secret(k);
      let last = 0;
      const seen = (n) => { last = Math.max(last, n); return n; };
      const stores = JSON.parse(N.dbSchema(id)).map(([n, name, path, auto, list]) => ({ id: seen(n), name, path, auto, gone: false, made: [], indexes: list.map(([i, name, path, unique, multi]) => ({ id: seen(i), name, path, unique, multi, gone: false })) }));
      for (const s of stores) s.made = [...s.indexes];
      put(this, { id, name, version, stores, last, closing: false, txs: new Set(), upgrade: null });
      here.set(id, this);
    }
    get name() { return this._.name; }
    get version() { return this._.version; }
    get objectStoreNames() { return names(this._.stores.map((s) => s.name)); }
    transaction(scope, mode, opts) {
      need(arguments, 1);
      scope = scope !== null && typeof scope === 'object' && typeof scope[Symbol.iterator] === 'function' ? Array.from(scope, String) : [String(scope)];
      mode = mode === undefined ? 'readonly' : String(mode);
      if (!['readonly', 'readwrite', 'versionchange'].includes(mode)) throw new TypeError('not a mode: ' + mode);
      const how = opts && opts.durability !== undefined ? String(opts.durability) : 'default';
      if (!['default', 'strict', 'relaxed'].includes(how)) throw new TypeError('not a durability: ' + how);
      if (this._.upgrade) fail('InvalidStateError', 'the version is being changed');
      if (this._.closing) fail('InvalidStateError', 'the database is closed');
      const stores = [...new Set(scope)].map((n) => this._.stores.find((s) => s.name === n) || fail('NotFoundError', 'there is no store of the name ' + n));
      if (!stores.length) fail('InvalidAccessError', 'no stores are named');
      if (mode === 'versionchange') throw new TypeError('not a mode for this');
      return new IDBTransaction(KEY, this, mode, stores, how);
    }
    createObjectStore(name, opts) {
      need(arguments, 1);
      name = String(name); opts = opts || {};
      const tx = this._.upgrade;
      if (!tx) fail('InvalidStateError', 'only while the version changes');
      live(tx);
      const auto = !!opts.autoIncrement, path = opts.keyPath === undefined || opts.keyPath === null ? null : pathOf(opts.keyPath);
      if (this._.stores.some((s) => s.name === name)) fail('ConstraintError', 'there is a store of that name');
      if (auto && path !== null && (path === '' || typeof path !== 'string')) fail('InvalidAccessError', 'a generated key needs one path to go to');
      const s = { id: ++this._.last, name, path, auto, gone: false, indexes: [], made: [] };
      this._.stores.push(s);
      change(tx, 'make', s.id, 0, JSON.stringify(name), JSON.stringify(path), auto);
      return handle(tx, s);
    }
    deleteObjectStore(name) {
      need(arguments, 1);
      const tx = this._.upgrade;
      if (!tx) fail('InvalidStateError', 'only while the version changes');
      live(tx);
      name = String(name);
      const i = this._.stores.findIndex((s) => s.name === name);
      if (i < 0) fail('NotFoundError', 'there is no store of the name ' + name);
      const [s] = this._.stores.splice(i, 1);
      s.gone = true;
      change(tx, 'drop', s.id);
    }
    close() { this._.closing = true; shut(this); }
  }
  handlerProp(IDBDatabase, ['abort', 'close', 'error', 'versionchange']);
  // It is closed when its last transaction is over.
  const shut = (db) => { if (!db._.txs.size && here.delete(db._.id)) { N.dbClose(db._.id); wake(); } };

  // What waits for others to finish is tried now and then, and when something here has finished.
  let idle = new Set();
  const again = (f) => { const once = () => { if (idle.delete(once)) f(); }; idle.add(once); addTimer(once, 10, [], false); };
  const wake = () => { if (!idle.size) return; const all = [...idle]; addTimer(() => all.forEach((f) => f()), 0, [], false); };

  // Opening and deleting take their turns, by name.
  const turns = new Map();
  function turn(name, job) {
    const done = () => { list.shift(); if (list.length) addTimer(list[0], 0, [], false); else turns.delete(name); };
    const text = JSON.stringify(name);
    const go = () => { const lock = N.dbLock(text); if (!lock) { again(go); return; } job(lock, () => { N.dbClose(lock); wake(); done(); }); };
    let list = turns.get(name);
    if (list) { list.push(go); return; }
    turns.set(name, list = [go]);
    addTimer(go, 0, [], false);
  }
  // Ask those who have the database open to close it, and wait until they do.
  function alone(r, lock, from, to, then) {
    const open = N.dbOthers(lock);
    let far = false;
    for (let i = 0; i < open.length; i += 2) {
      const db = here.get(open[i]);
      if (db) changes(db, from, to); else { far = true; N.portSay(open[i + 1], JSON.stringify([open[i], from, to])); }
    }
    let left = far ? 40 : 0, said = false;
    const look = () => {
      if (!N.dbOthers(lock).length) { then(); return; }
      if (left-- <= 0 && !said) { said = true; dispatch(r, new IDBVersionChangeEvent('blocked', { oldVersion: from, newVersion: to })); }
      again(look);
    };
    look();
  }
  const answer = (r, result, wrong) => { settle(r, result, wrong); dispatch(r, new Event(wrong ? 'error' : 'success', wrong ? { bubbles: true, cancelable: true } : {})); };
  function upgrade(r, lock, name, from, to, over) {
    const db = new IDBDatabase(KEY, N.dbConnect(lock, listen()), name, to), tx = new IDBTransaction(KEY, db, 'versionchange', [], 'default'), t = tx._;
    const was = db._.stores.map((s) => [s, s.name, s.indexes.map((x) => [x, x.name])]);
    db._.upgrade = tx;
    t.active = false;
    t.queue.push(() => N.dbChange(t.id, 'version', to));
    t.start = () => {
      settle(r, db, null);
      r._.tx = tx;
      tell(tx, r, new IDBVersionChangeEvent('upgradeneeded', { oldVersion: from, newVersion: to }));
    };
    // Stores and indexes are again what they were.
    t.undo = () => {
      for (const s of db._.stores) { s.gone = true; for (const x of s.indexes) x.gone = true; }
      db._.stores = was.map(([s, name, list]) => { s.gone = false; s.name = name; s.indexes = list.map(([x, name]) => { x.gone = false; x.name = name; return x; }); s.made = [...s.indexes]; return s; });
      db._.version = from;
    };
    t.after = (good) => {
      r._.tx = null;
      if (!good) { shut(db); over(); answer(r, undefined, error('AbortError', 'the change of the version was aborted')); return; }
      over();
      if (db._.closing) answer(r, undefined, error('AbortError', 'the database was closed')); else answer(r, db, null);
    };
  }
  class IDBFactory {
    constructor(k) { secret(k); }
    open(name, version) {
      need(arguments, 1);
      name = String(name);
      if (version !== undefined) {
        version = Math.trunc(Number(version));
        if (!(version >= 1 && version <= 9007199254740991)) throw new TypeError('not a valid version');
      }
      if (!N.dbOrigin()) fail('SecurityError', 'a page without an origin has no databases');
      const r = new IDBOpenDBRequest(KEY, null, null);
      turn(name, (lock, over) => {
        const old = N.dbVersion(lock), want = version === undefined ? old || 1 : version;
        if (want < old) { over(); answer(r, undefined, error('VersionError', 'the database has the higher version ' + old)); return; }
        if (want > old) { alone(r, lock, old, want, () => upgrade(r, lock, name, old, want, over)); return; }
        const db = new IDBDatabase(KEY, N.dbConnect(lock, listen()), name, old);
        over();
        answer(r, db, null);
      });
      return r;
    }
    deleteDatabase(name) {
      need(arguments, 1);
      name = String(name);
      if (!N.dbOrigin()) fail('SecurityError', 'a page without an origin has no databases');
      const r = new IDBOpenDBRequest(KEY, null, null);
      turn(name, (lock, over) => {
        const old = N.dbVersion(lock);
        const gone = () => { if (old) N.dbDestroy(lock); over(); settle(r, undefined, null); dispatch(r, new IDBVersionChangeEvent('success', { oldVersion: old, newVersion: null })); };
        if (old) alone(r, lock, old, null, gone); else gone();
      });
      return r;
    }
    databases() {
      if (!N.dbOrigin()) return Promise.reject(error('SecurityError', 'a page without an origin has no databases'));
      const l = N.dbList(), out = [];
      for (let i = 0; i < l.length; i += 2) out.push({ name: JSON.parse(l[i]), version: l[i + 1] });
      return Promise.resolve(out);
    }
    cmp(a, b) { need(arguments, 2); return byUnits(keyOf(a), keyOf(b)); }
  }
  const parts = { DOMStringList, IDBFactory, IDBRequest, IDBOpenDBRequest, IDBDatabase, IDBTransaction, IDBObjectStore, IDBIndex, IDBCursor, IDBCursorWithValue, IDBKeyRange, IDBRecord, IDBVersionChangeEvent };
  for (const k of Object.keys(parts)) { Object.defineProperty(parts[k].prototype, Symbol.toStringTag, { value: k, configurable: true }); expose(k, parts[k]); }
  expose('indexedDB', new IDBFactory(KEY));
  delete g.__inner;
})(globalThis);
