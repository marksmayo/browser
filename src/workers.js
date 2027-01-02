// Web Workers (https://html.spec.whatwg.org/multipage/workers.html): scripts on threads of their
// own. Values cross as text (JSON with tags) and the buffers they hold.
(function (g) {
  'use strict';
  const { N, def, addTimer, dispatch, handlerProp, EventTarget, Event, MessageEvent, ErrorEvent, MessagePort, Blob, File, fail, expose, transfer, decodeText, heard, resolve } = g.__inner;
  const inner = g.__inner, reported = inner.reported;
  Object.assign(g.__inner, { pack, unpack });
  const VIEWS = ['Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array', 'Int32Array', 'Uint32Array', 'Float16Array', 'Float32Array', 'Float64Array', 'BigInt64Array', 'BigUint64Array', 'DataView'];
  const known = new Set(Object.getOwnPropertyNames(g));
  // Shapes: what they are made of, and how they are made of it again.
  const SHAPES = { DOMRect: (v) => v._r, DOMRectReadOnly: (v) => v._r, DOMPoint: (v) => v._p, DOMPointReadOnly: (v) => v._p, DOMMatrix: (v) => [[...(v.is2D ? [v.a, v.b, v.c, v.d, v.e, v.f] : v._m)]], DOMMatrixReadOnly: (v) => [[...(v.is2D ? [v.a, v.b, v.c, v.d, v.e, v.f] : v._m)]] };
  const ERRORS = ['EvalError', 'RangeError', 'ReferenceError', 'SyntaxError', 'TypeError', 'URIError'];
  const no = (what) => fail('DataCloneError', what + ' cannot be cloned');

  // ---------------------------------------------------------------- ports that lead to another thread
  const ports = new Map();
  g.__inner.ports = ports;
  // What the port says goes out by number, to whichever thread holds the other end.
  function faraway(port, id, other) {
    def(port, '_id', id); def(port, '_far', other); def(port, '_other', null);
    ports.set(id, port);
    N.portHere(id);
  }
  // Give up a port that goes to another thread: answers its two numbers.
  function sendAway(port) {
    if (port._closed) no('a closed port');
    if (!port._far) {
      const [a, b] = N.portPair();
      const other = port._other;
      def(port, '_id', a); def(port, '_far', b);
      if (other) faraway(other, b, a);
    } else ports.delete(port._id);
    N.portLeaves(port._id);
    for (const q of (port._queue || []).splice(0)) N.portSay(port._id, ...pack(q, []));
    const ids = [port._id, port._far];
    def(port, '_closed', true); def(port, '_far', null); def(port, '_other', null);
    return ids;
  }

  // ---------------------------------------------------------------- packing
  const num = (v) => (Number.isFinite(v) && !Object.is(v, -0) ? v : ['n', Object.is(v, -0) ? '-0' : String(v)]);
  // Answers [text, buffer, buffer, ...].
  function pack(value, moved) {
    const seen = new Map(), buffers = [];
    const gone = new Set(moved);
    if (gone.size !== moved.length) no('something listed twice');
    for (const m of moved) if (!(m instanceof ArrayBuffer) && !(m instanceof MessagePort) && !(g.ReadableStream && m instanceof g.ReadableStream) && !(g.ImageBitmap && m instanceof g.ImageBitmap)) no('something that is not transferable');
    const buffer = (b) => { if (b.detached) no('a detached buffer'); buffers.push(b); return buffers.length - 1; };
    const walk = (v) => {
      switch (typeof v) {
        case 'string': case 'boolean': return v;
        case 'number': return num(v);
        case 'undefined': return ['u'];
        case 'bigint': return ['i', String(v)];
        case 'function': return no('a function');
        case 'symbol': return no('a symbol');
      }
      if (v === null) return null;
      if (seen.has(v)) return ['r', seen.get(v)];
      seen.set(v, seen.size);
      if (Array.isArray(v)) {
        const keys = Object.keys(v);
        if (keys.length === v.length) return ['a', v.map(walk)];
        return ['s', v.length, keys.map((k) => [k, walk(v[k])])];
      }
      if (v instanceof ArrayBuffer) return ['b', buffer(v)];
      if (ArrayBuffer.isView(v)) {
        const kind = VIEWS.find((k) => g[k] && v instanceof g[k]);
        const inner = seen.has(v.buffer) ? ['r', seen.get(v.buffer)] : (seen.set(v.buffer, seen.size), ['b', buffer(v.buffer)]);
        return ['v', kind, inner, v.byteOffset, kind === 'DataView' ? v.byteLength : v.length];
      }
      if (v instanceof Date) return ['d', +v];
      if (v instanceof RegExp) return ['x', v.source, v.flags];
      if (v instanceof Map) { const l = [...v]; return ['m', l.map(([k, x]) => [walk(k), walk(x)])]; }
      if (v instanceof Set) { const l = [...v]; return ['t', l.map(walk)]; }
      if (v instanceof Blob) return ['l', v._type, buffer(v._bytes.buffer), v instanceof File ? v.name : null, v instanceof File ? v.lastModified : 0];
      if (v instanceof g.DOMException) return ['q', v.name, v.message];
      if (v instanceof Error) return ['e', ERRORS.includes(v.name) ? v.name : 'Error', String(v.message), typeof v.stack === 'string' ? v.stack : ''];
      if (v instanceof Boolean || v instanceof BigInt || v instanceof Number || v instanceof String) return ['w', walk(v.valueOf())];
      if (g.ImageData && v instanceof g.ImageData) return ['g', walk(v.data), v.width, v.height];
      if (v instanceof MessagePort) { if (!gone.has(v)) no('a port that is not in the list of what to transfer'); return ['p', ...sendAway(v)]; }
      if (g.ImageBitmap && v instanceof g.ImageBitmap) {
        const c = new g.OffscreenCanvas(v.width, v.height), x = c.getContext('2d');
        x.drawImage(v, 0, 0);
        return ['k', walk(x.getImageData(0, 0, v.width, v.height).data), v.width, v.height];
      }
      if (g.Node && v instanceof g.Node) no('a node');
      const shape = v.constructor && Object.hasOwn(SHAPES, v.constructor.name) && v.constructor === g[v.constructor.name] ? v.constructor.name : null;
      if (shape) return ['y', shape, SHAPES[shape](v).map((x) => (Array.isArray(x) ? x.map(num) : num(x)))];
      const tag = Object.prototype.toString.call(v);
const kind = tag.slice(8, -1);
      // What the platform has and does not say how to copy.
      if (kind !== 'Object' && known.has(kind) && typeof g[kind] === 'function' && v instanceof g[kind]) no('a ' + kind);
      return ['o', Object.keys(v).map((k) => [k, walk(v[k])])];
    };
    const text = JSON.stringify(walk(value));
    // Ports may go along without being mentioned.
    const more = JSON.stringify(moved.filter((m) => m instanceof MessagePort).map((p) => seen.has(p) ? ['r', seen.get(p)] : (seen.set(p, seen.size), ['p', ...sendAway(p)])));
    const out = ['[' + text + ',' + more + ']', ...buffers.map((b) => b.slice ? b : b)];
    out.after = () => { for (const m of moved) if (m instanceof ArrayBuffer) m.transfer(); else if (m.close && !(m instanceof MessagePort)) m.close(); };
    return out;
  }
  // The value, and the ports that came with it.
  function unpack(text, buffers) {
    const seen = [];
    const keep = (v) => { seen.push(v); return v; };
    const walk = (t) => {
      if (t === null || typeof t !== 'object') return t;
      switch (t[0]) {
        case 'n': return +t[1];
        case 'u': return undefined;
        case 'i': return BigInt(t[1]);
        case 'r': return seen[t[1]];
        case 'a': { const l = keep([]); for (const x of t[1]) l.push(walk(x)); return l; }
        case 's': { const l = keep([]); l.length = t[1]; for (const [k, x] of t[2]) l[k] = walk(x); return l; }
        case 'b': return keep(buffers[t[1]]);
        case 'v': { const at = seen.length; keep(null); return seen[at] = new g[t[1]](walk(t[2]), t[3], t[4]); }
        case 'd': return keep(new Date(t[1]));
        case 'x': return keep(new RegExp(t[1], t[2]));
        case 'm': { const m = keep(new Map()); for (const [k, x] of t[1]) { const a = walk(k); m.set(a, walk(x)); } return m; }
        case 't': { const s = keep(new Set()); for (const x of t[1]) s.add(walk(x)); return s; }
        case 'l': { if (!g.Blob) fail('DataCloneError', 'there are no blobs here'); const o = { type: t[1] }; return keep(t[3] === null ? new Blob([buffers[t[2]]], o) : new File([buffers[t[2]]], t[3], { type: t[1], lastModified: t[4] })); }
        case 'q': return keep(new g.DOMException(t[2], t[1]));
        case 'e': { const e = keep(new g[t[1]](t[2])); if (t[3]) def(e, 'stack', t[3]); return e; }
        case 'y': return keep(new g[t[1]](...t[2].map((x) => (Array.isArray(x) && x[0] !== 'n' ? x.map(walk) : walk(x)))));
        case 'w': return keep(Object(walk(t[1])));
        case 'g': { const at = seen.length; keep(null); return seen[at] = new g.ImageData(walk(t[1]), t[2], t[3]); }
        case 'k': {
          const at = seen.length; keep(null);
          const c = new g.OffscreenCanvas(t[2], t[3]);
          c.getContext('2d').putImageData(new g.ImageData(walk(t[1]), t[2], t[3]), 0, 0);
          return seen[at] = c.transferToImageBitmap();
        }
        case 'p': { const p = keep(new MessagePort()); def(p, '_waits', true); faraway(p, t[1], t[2]); return p; }
        case 'o': { const o = keep({}); for (const [k, x] of t[1]) { const v = walk(x); if (k in o) Object.defineProperty(o, k, { value: v, writable: true, enumerable: true, configurable: true }); else o[k] = v; } return o; }
      }
      return undefined;
    };
    const [value, came] = JSON.parse(text);
    return [walk(value), came.map(walk)];
  }
  const listOf = (opts) => opts === undefined || opts === null ? [] : Array.from(typeof opts[Symbol.iterator] === 'function' ? opts : opts.transfer || []);
  const post = (say, data, opts) => { const p = pack(data, listOf(opts)); say(...p); p.after(); };
  const arrived = (target, text, buffers) => {
    let data, came;
    try { [data, came] = unpack(text, buffers); } catch (e) { dispatch(target, new MessageEvent('messageerror', {})); return; }
    dispatch(target, new MessageEvent('message', { data, ports: came }));
  };

  // ---------------------------------------------------------------- ports in general
  // Messages wait until the port is started, which giving it a handler does.
  const deliver = (port, text, buffers) => {
    if (port._take) { port._take(text); return; }
    if (port._closed) return;
    if (port._waits) { if (!port._mail) def(port, '_mail', []); port._mail.push([text, buffers]); return; }
    arrived(port, text, buffers);
  };
  const near = MessagePort.prototype.postMessage;
  Object.assign(MessagePort.prototype, {
    postMessage(data, opts) {
      const list = listOf(opts);
      if (list.includes(this)) no('a port sent through itself');
      if (this._closed) return;
      if (this._far) { post((...p) => N.portSay(this._far, ...p), data, opts); return; }
      if (!list.length) { near.call(this, data); return; }
      const other = this._other;
      if (!other) return;
      const p = pack(data, list), buffers = p.slice(1).map((b) => b.slice(0));
      p.after();
      addTimer(() => { if (!other._closed) { def(other, '_waits', false); arrived(other, p[0], buffers); } }, 0, [], false);
    },
    start() {
      if (!this._waits) return;
      def(this, '_waits', false);
      for (const m of (this._mail || []).splice(0)) addTimer(() => deliver(this, ...m), 0, [], false);
    },
    close() { def(this, '_closed', true); if (this._id) { ports.delete(this._id); N.portLeaves(this._id, true); } },
  });
  const on = Object.getOwnPropertyDescriptor(MessagePort.prototype, 'onmessage');
  Object.defineProperty(MessagePort.prototype, 'onmessage', { get: on.get, set(f) { on.set.call(this, f); this.start(); }, configurable: true, enumerable: true });

  // ---------------------------------------------------------------- the page's side
  const workers = new Map();
  class Worker extends EventTarget {
    constructor(address, opts) {
      super();
      if (!arguments.length) throw new TypeError('a worker needs the address of its script');
      opts = opts || {};
      const type = opts.type === undefined ? 'classic' : String(opts.type);
      if (type !== 'classic' && type !== 'module') throw new TypeError('not a type of worker: ' + type);
      const url = resolve(String(address));
      if (url === null) fail('SyntaxError', 'not an address: ' + address);
      const id = N.worker(url, type === 'module', opts.name === undefined ? '' : String(opts.name), inner.askingFor(arguments[2]));
      if (!id) fail('SecurityError', 'a worker\'s script has to be of the same origin');
      def(this, '_n', id);
      workers.set(id, this);
    }
    postMessage(data, opts) { post((...p) => N.tellWorker(this._n, ...p), data, opts); }
    terminate() { workers.delete(this._n); N.endWorker(this._n); }
  }
  handlerProp(Worker, ['message', 'messageerror', 'error']);
  expose('Worker', Worker);
  heard((id, kind, text, buffers) => {
    if (kind === 'port') { const p = ports.get(id); if (p) deliver(p, text, buffers); return; }
    if (kind === 'audio') { if (id) inner.audioSays(id, text, buffers); else { const m = JSON.parse(text); if (m[0] === 'opened' || m[0] === 'turn') inner.mediaSays(...m); else inner.micSays(id, text); }; return; }
    if (kind === 'service') { inner.serviceSays(text, buffers); return; }
    if (kind === 'told') { if (inWorker) arrived(g, text, buffers); return; }
    const w = workers.get(id);
    if (!w) return;
    if (kind === 'post') arrived(w, text, buffers);
    else if (kind === 'error') {
      const e = JSON.parse(text);
      const ev = new ErrorEvent('error', Object.assign({ cancelable: true }, e));
      if (dispatch(w, ev) !== false && !ev.defaultPrevented && inWorker) N.workerError(text);
    } else if (kind === 'closed') workers.delete(id);
  });
  // Through a list of what to move, a clone is made as if for another thread.
  expose('structuredClone', { structuredClone(value, opts) {
    if (!arguments.length) throw new TypeError('nothing to clone');
    const p = pack(value, listOf(opts)), buffers = p.slice(1).map((b) => b.slice(0));
    p.after();
    return unpack(p[0], buffers)[0];
  } }.structuredClone);

  // ---------------------------------------------------------------- the worker's side
  let inWorker = false;
  const EXPOSED = new Set(('self console navigator performance setTimeout setInterval clearTimeout clearInterval requestAnimationFrame cancelAnimationFrame queueMicrotask addEventListener removeEventListener dispatchEvent ' +
    'DOMException Event CustomEvent EventTarget XMLHttpRequest XMLHttpRequestUpload XMLHttpRequestEventTarget DOMRect DOMRectReadOnly DOMPoint DOMPointReadOnly DOMMatrix DOMMatrixReadOnly DOMQuad FileList crypto Crypto CryptoKey SubtleCrypto fetch atob btoa structuredClone ' +
    'URL URLSearchParams Blob File FileReader FormData Headers Request Response AbortController AbortSignal TextEncoder TextDecoder MessageEvent MessageChannel MessagePort ErrorEvent ProgressEvent PromiseRejectionEvent CloseEvent ' +
    'WebSocket EventSource BroadcastChannel ImageData OffscreenCanvas OffscreenCanvasRenderingContext2D ImageBitmap createImageBitmap Path2D CanvasGradient CanvasPattern TextMetrics FontFace FontFaceSet PerformanceObserver PerformanceEntry PerformanceMark PerformanceMeasure isSecureContext Intl reportError scheduler location origin ' +
    'CountQueuingStrategy ByteLengthQueuingStrategy ReadableStream ReadableStreamDefaultReader ReadableStreamBYOBReader ReadableStreamDefaultController ReadableByteStreamController WritableStream WritableStreamDefaultWriter ' +
    'WritableStreamDefaultController TransformStream TransformStreamDefaultController TextDecoderStream TextEncoderStream CompressionStream DecompressionStream Worker ' +
    'caches Cache CacheStorage StorageManager indexedDB IDBFactory IDBRequest IDBOpenDBRequest IDBDatabase IDBTransaction IDBObjectStore IDBIndex IDBCursor IDBCursorWithValue IDBKeyRange IDBRecord IDBVersionChangeEvent DOMStringList').split(' '));
  g.__beWorker = function (name, url) {
    inWorker = true;
    for (const k of Object.getOwnPropertyNames(g)) if (!k.startsWith('__') && !own.has(k) && !EXPOSED.has(k)) delete g[k];
    class WorkerGlobalScope extends EventTarget { constructor() { throw new TypeError('Illegal constructor'); } }
    class DedicatedWorkerGlobalScope extends WorkerGlobalScope {}
    Object.setPrototypeOf(g, DedicatedWorkerGlobalScope.prototype);
    def(g, 'WorkerGlobalScope', WorkerGlobalScope); def(g, 'DedicatedWorkerGlobalScope', DedicatedWorkerGlobalScope);
    class WorkerLocation { toString() { return url; } }
    const at = new URL(url), loc = new WorkerLocation();
    for (const k of ['href', 'origin', 'protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash']) Object.defineProperty(loc, k, { value: at[k], enumerable: true });
    def(g, 'WorkerLocation', WorkerLocation); def(g, 'location', loc);
    class WorkerNavigator {}
    const nav = Object.assign(new WorkerNavigator(), Object.fromEntries(['userAgent', 'appName', 'appCodeName', 'appVersion', 'product', 'platform', 'userAgentData', 'language', 'languages', 'onLine', 'hardwareConcurrency'].map((k) => [k, g.navigator[k]])));
    inner.workerNavigator(nav);
    def(g, 'WorkerNavigator', WorkerNavigator); def(g, 'navigator', nav);
    def(g, 'self', g); def(g, 'name', name);
    for (const k of ['message', 'messageerror', 'error', 'unhandledrejection', 'rejectionhandled', 'languagechange', 'online', 'offline']) g['on' + k] = null;
    def(g, 'postMessage', (data, opts) => post(N.workerPost, data, opts));
    def(g, 'close', () => N.workerClose());
    def(g, 'importScripts', (...list) => {
      for (const u of list.map((u) => resolve(String(u)))) {
        const r = u === null ? null : transfer(u, 'GET', [], null, 'script', 'include');
        if (r === null || r.status < 200 || r.status > 299) fail('NetworkError', 'the script could not be loaded: ' + u);
        (0, eval)(decodeText(r) + '\n//# sourceURL=' + u);
      }
    });
    reported((ev) => N.workerError(JSON.stringify({ message: ev.message, filename: ev.filename || url, lineno: ev.lineno, colno: ev.colno })));
  };
  // What the language brings, which a worker keeps.
  const own = new Set(('Object Function Array String Number Boolean Symbol BigInt Math JSON Date RegExp Map Set WeakMap WeakSet WeakRef FinalizationRegistry Promise Proxy Reflect Error AggregateError EvalError RangeError ReferenceError SyntaxError TypeError URIError SuppressedError ' +
    'ArrayBuffer SharedArrayBuffer Atomics DataView Iterator AsyncIterator DisposableStack AsyncDisposableStack globalThis undefined NaN Infinity eval parseInt parseFloat isNaN isFinite encodeURI encodeURIComponent decodeURI decodeURIComponent escape unescape WebAssembly gc print').split(' ').concat(VIEWS));
  inner.own = own;
})(globalThis);
