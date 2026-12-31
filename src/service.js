// Service workers (https://w3c.github.io/ServiceWorker/) and the Cache API, as scripts see them.
// `service.rs` knows what is registered and `hoard.rs` keeps the caches. This is read when a page
// first looks for any of it, and in every service worker.
(function (g) {
  'use strict';
  const I = g.__later, { N, def, addTimer, dispatch, handlerProp, EventTarget, Event, MessageEvent, pack, unpack, fail, transfer, decodeText, Request, Response, Headers } = I;
  const { DOMException, Promise, JSON } = g;
  const KEY = {};
  const secret = (k) => { if (k !== KEY) throw new TypeError('Illegal constructor'); };
  const need = (args, n) => { if (args.length < n) throw new TypeError(n + ' argument' + (n > 1 ? 's' : '') + ' needed'); };
  const wrong = (name, text) => (name === 'TypeError' ? new TypeError(text) : new DOMException(text, name));
  const parse = (u, base) => N.urlParse(String(u), base);
  const listOf = (opts) => (opts === undefined || opts === null ? [] : Array.from(typeof opts[Symbol.iterator] === 'function' ? opts : opts.transfer || []));
  const bufferOf = (b) => (b.byteOffset === 0 && b.byteLength === b.buffer.byteLength ? b.buffer : b.slice().buffer);

  // ---------------------------------------------------------------- asking the browser
  // What can be answered at once is; for the rest there is a promise.
  const waiting = new Map();
  let last = 0;
  const now = (what, args, ...buffers) => {
    const t = N.sw(what, JSON.stringify(args), ...buffers), v = t === null ? null : JSON.parse(t);
    if (v !== null && v.e) throw wrong(...v.e);
    return v;
  };
  // What `made` makes of the answer is made as it comes: news that comes after it is newer.
  const ask = (what, args, made) => new Promise((resolve, reject) => {
    const n = ++last;
    waiting.set(n, [(v) => resolve(made ? made(v) : v), reject]);
    try { now(what, [n, ...args]); } catch (e) { waiting.delete(n); reject(e); }
  });

  // ---------------------------------------------------------------- workers and registrations
  class ServiceWorker extends EventTarget {
    constructor(k, id, url, state) { secret(k); super(); def(this, '_n', id); def(this, '_url', url); def(this, '_state', state); }
    get scriptURL() { return this._url; }
    get state() { return this._state; }
    postMessage(data, opts) {
      need(arguments, 1);
      const p = pack(data, listOf(opts));
      now('post', [this._n, this._from, p[0]], ...p.slice(1));
      p.after();
    }
  }
  handlerProp(ServiceWorker, ['statechange', 'error']);
  class NavigationPreloadManager {
    constructor(k, id) { secret(k); def(this, '_n', id); }
    _ask(on, says) { return new Promise((resolve) => resolve(now('preload', [this._n, on, says]))); }
    enable() { return this._ask(true, null).then(() => undefined); }
    disable() { return this._ask(false, null).then(() => undefined); }
    setHeaderValue(v) {
      if (!arguments.length) return Promise.reject(new TypeError('a value is needed'));
      v = String(v);
      return /[\0\r\n]|[^\0-\xff]/.test(v) ? Promise.reject(new TypeError('not the value of a header')) : this._ask(null, v.trim()).then(() => undefined);
    }
    getState() { return this._ask(null, null).then((s) => ({ enabled: s[0], headerValue: s[1] })); }
  }
  class ServiceWorkerRegistration extends EventTarget {
    constructor(k, id, scope) { secret(k); super(); def(this, '_n', id); def(this, '_scope', scope); def(this, '_at', {}); }
    get installing() { return this._at.installing || null; }
    get waiting() { return this._at.waiting || null; }
    get active() { return this._at.active || null; }
    get scope() { return this._scope; }
    get updateViaCache() { return this._at.via; }
    get navigationPreload() { if (!this._pre) def(this, '_pre', new NavigationPreloadManager(KEY, this._n)); return this._pre; }
    update() { return ask('update', [this._n], (r) => this._book.registration(r)); }
    unregister() { return ask('unregister', [this._n]); }
  }
  handlerProp(ServiceWorkerRegistration, ['updatefound']);

  // The workers and registrations one document knows of: always the same objects for the same things.
  const books = new Set();
  class Book {
    constructor(doc) { this.doc = doc; this.workers = new Map(); this.regs = new Map(); books.add(this); }
    worker(w) {
      if (!w) return null;
      let o = this.workers.get(w[0]);
      if (!o) { o = new ServiceWorker(KEY, w[0], w[1], w[2]); def(o, '_from', this.doc); this.workers.set(w[0], o); }
      return o;
    }
    registration(r) {
      if (!r) return undefined;
      let o = this.regs.get(r.id);
      if (!o) { o = new ServiceWorkerRegistration(KEY, r.id, r.scope); def(o, '_book', this); this.regs.set(r.id, o); }
      Object.assign(o._at, { via: r.via, installing: this.worker(r.installing), waiting: this.worker(r.waiting), active: this.worker(r.active) });
      return o;
    }
    // Something has happened to them.
    hear(m) {
      if (m.k === 'reg') { if (this.regs.has(m.r.id)) this.registration(m.r); }
      else if (m.k === 'found') { const r = this.regs.get(m.r); if (r) dispatch(r, new Event('updatefound')); }
      else if (m.k === 'state') {
        const w = this.workers.get(m.w);
        if (w && w._state !== m.s) { def(w, '_state', m.s); dispatch(w, new Event('statechange')); }
      }
    }
  }

  // ---------------------------------------------------------------- the page's side
  const containers = new Map();
  class ServiceWorkerContainer extends EventTarget {
    constructor(k, doc) {
      secret(k); super();
      const id = doc ? I.idOf(doc) : 0;
      def(this, '_doc', doc); def(this, '_id', id); def(this, '_book', new Book(id));
      const c = now('controller', [id]) || ['', null];
      def(this, '_name', c[0]); def(this, '_ctl', this._book.worker(c[1]));
      // What is sent to a page waits until it has been read, or it asks for it.
      def(this, '_mail', []);
      const d = doc || g.document;
      if (!d || d.readyState !== 'loading') def(this, '_mail', null);
      else d.addEventListener('DOMContentLoaded', () => this.startMessages());
    }
    get _url() { return this._doc ? this._doc.baseURI : g.document ? g.document.baseURI : g.location.href; }
    get _own() { return this._doc ? this._doc.URL : g.location.href; }
    get controller() { return this._ctl; }
    get ready() {
      if (!this._ready) {
        let done;
        def(this, '_ready', new Promise((r) => { done = r; }));
        def(this, '_look', () => {
          const r = now('match', [this._own]);
          if (r && r.active) { def(this, '_look', null); done(this._book.registration(r)); }
        });
        this._look();
      }
      return this._ready;
    }
    register(script, opts) {
      return new Promise((resolve) => {
        need(arguments, 1);
        opts = opts || {};
        const type = opts.type === undefined ? 'classic' : String(opts.type), via = opts.updateViaCache === undefined ? 'imports' : String(opts.updateViaCache);
        if (!['classic', 'module'].includes(type)) throw new TypeError('not a type of worker: ' + type);
        if (!['imports', 'all', 'none'].includes(via)) throw new TypeError('not a way to use the cache: ' + via);
        const at = parse(script, this._url);
        if (at === null) throw new TypeError('not an address: ' + script);
        const scope = opts.scope === undefined ? parse('./', at[0]) : parse(opts.scope, this._url);
        if (scope === null) throw new TypeError('not an address: ' + opts.scope);
        for (const u of [at, scope]) {
          if (!/^https?:$/.test(u[1])) throw new TypeError('a service worker has an address of http or https: ' + u[0]);
          if (/%2f|%5c/i.test(u[6])) throw new TypeError('the address holds a slash that is written as something else: ' + u[0]);
        }
        const bare = (u) => u[0].replace(/#.*$/, '');
        resolve(ask('register', [bare(at), bare(scope), type === 'module', via], (r) => this._book.registration(r)));
      });
    }
    getRegistration(url) {
      return new Promise((resolve) => {
        const u = parse(url === undefined ? '' : url, this._url);
        if (u === null) throw new TypeError('not an address: ' + url);
        resolve(this._book.registration(now('match', [u[0]])));
      });
    }
    getRegistrations() { return new Promise((resolve) => resolve(Object.freeze(now('list', []).map((r) => this._book.registration(r))))); }
    startMessages() { const m = this._mail; def(this, '_mail', null); for (const x of m || []) addTimer(() => this._take(...x), 0, [], false); }
    _take(m, buffers) {
      if (this._mail) { this._mail.push([m, buffers]); return; }
      const init = { origin: m.o, source: this._book.worker(m.w) };
      let type = 'message';
      try { [init.data, init.ports] = unpack(m.t, buffers); } catch (e) { type = 'messageerror'; }
      dispatch(this, new MessageEvent(type, init));
    }
    _hear(m, buffers) {
      this._book.hear(m);
      if (m.k === 'ctl' && m.c === this._name) {
        def(this, '_ctl', this._book.worker(m.w));
        dispatch(this, new Event('controllerchange'));
      } else if (m.k === 'msg' && m.c === this._name) this._take(m, buffers);
      if (this._look && (m.k === 'reg' || m.k === 'state')) this._look();
    }
  }
  handlerProp(ServiceWorkerContainer, ['controllerchange', 'message', 'messageerror']);
  const on = Object.getOwnPropertyDescriptor(ServiceWorkerContainer.prototype, 'onmessage');
  Object.defineProperty(ServiceWorkerContainer.prototype, 'onmessage', { get: on.get, set(f) { on.set.call(this, f); this.startMessages(); }, configurable: true, enumerable: true });

  const early = [];
  function hear(text, buffers) {
    const m = JSON.parse(text);
    if (m.k === 'ans') {
      const w = waiting.get(m.n);
      waiting.delete(m.n);
      if (w) { if (m.e) w[1](wrong(...m.e)); else w[0](m.v); }
      return;
    }
    if (m.k === 'ev') { happen(m, buffers); return; }
    if (m.k === 'ahead') { arrivedAhead(m, buffers); return; }
    if (mine) mine.hear(m);
    let known = false;
    for (const c of containers.values()) { known = known || c._name === m.c; c._hear(m, buffers); }
    // For a document that has not looked yet.
    if (m.k === 'msg' && !known && early.length < 1000) early.push([m, buffers]);
  }
  function container(doc) {
    const id = doc ? I.idOf(doc) : 0;
    let c = containers.get(id);
    if (!c || c._doc !== doc) {
      if (c) books.delete(c._book);
      c = new ServiceWorkerContainer(KEY, doc);
      containers.set(id, c);
      for (let i = 0; i < early.length; i++) if (early[i][0].c === c._name) { const [m] = early.splice(i--, 1); addTimer(() => c._take(...m), 0, [], false); }
    }
    return c;
  }

  // ---------------------------------------------------------------- caches
  const store = (what, args, ...body) => {
    const r = N.hoard(what, JSON.stringify(args), ...body);
    if (r === null) throw new DOMException('This page can keep nothing', 'SecurityError');
    return [JSON.parse(r[0]), r[1]];
  };
  const requestOf = (r) => (r instanceof Request ? r : new Request(r));
  const how = (o) => { o = o || {}; return { ignoreSearch: !!o.ignoreSearch, ignoreMethod: !!o.ignoreMethod, ignoreVary: !!o.ignoreVary }; };
  // What is asked for, as the native side wants it.
  const query = (r, o) => { r = requestOf(r); return [r.url, r.method, Array.from(r.headers), how(o)]; };
  // Make a response of what was found.
  function found(f) {
    if (!f) return undefined;
    const e = f.e, r = new Response(null);
    def(r, '_status', e[3]); def(r, '_statusText', e[4]); def(r, '_type', e[5]); def(r, '_url', e[6]); def(r, '_redirected', e[7]); def(r, '_headers', new Headers(e[8]));
    r._headers._lock();
    if (f.hidden) def(r, '_hidden', f.hidden);
    else { const b = store('body', [f.cache, f.n])[1]; def(r, '_body', b === null || (b.byteLength === 0 && [204, 205, 304].includes(e[3])) ? null : new Uint8Array(b)); }
    return r;
  }
  // The whole body of a response or request, which is read by this.
  async function bodyOf(r) { return r._body === null && !r._from ? null : r._take(); }
  function fit(q, r) {
    if (!/^https?:/.test(q.url)) throw new TypeError('only what http or https addresses hold can be kept');
    if (q.method !== 'GET') throw new TypeError('only the answers to GET can be kept');
    if (r.status === 206) throw new TypeError('a part of something cannot be kept');
    if ((r.headers.get('vary') || '').split(',').some((v) => v.trim() === '*')) throw new TypeError('a response that is different every time cannot be kept');
  }
  function write(cache, q, r, body) {
    const e = [q.url, q.method, Array.from(q.headers), r._hidden ? 0 : r.status, r.statusText, r.type, r.url, r.redirected, Array.from(r.headers)];
    const [v] = store('put', [cache, r._hidden || null, e], body ? bufferOf(body) : new ArrayBuffer(0));
    if (v !== true) throw new DOMException('It could not be kept: ' + v.e, 'QuotaExceededError');
  }
  class Cache {
    constructor(k, id) { secret(k); def(this, '_n', id); }
    async match(r, o) { need(arguments, 1); if (r instanceof Request && r.method !== 'GET' && !(o && o.ignoreMethod)) return undefined; return found(store('find', [this._n, ...query(r, o), 'first'])[0]); }
    async matchAll(r, o) { return Object.freeze(store('find', r === undefined ? [this._n, null, null, null, null, 'all'] : [this._n, ...query(r, o), 'all'])[0].map(found)); }
    async add(r) { need(arguments, 1); return this.addAll([r]); }
    async addAll(list) {
      need(arguments, 1);
      const qs = Array.from(list, (r) => {
        const q = requestOf(r);
        if (!/^https?:/.test(q.url) || q.method !== 'GET') throw new TypeError('only what http or https addresses hold, asked for with GET, can be kept');
        return q;
      });
      const stop = new g.AbortController();
      let rs;
      try {
        rs = await Promise.all(qs.map(async (q) => {
          const r = await g.fetch(q, { signal: stop.signal });
          if (r.type === 'error' || !r.ok) throw new TypeError('the answer was ' + r.status + ': ' + q.url);
          fit(q, r);
          return r;
        }));
      } catch (e) { stop.abort(); throw e; }
      const bodies = await Promise.all(rs.map(bodyOf));
      // Not two that would take each other's place.
      for (let i = 0; i < qs.length; i++) for (let j = 0; j < i; j++) {
        const vary = (rs[j].headers.get('vary') || '').split(',').map((v) => v.trim()).filter(Boolean);
        if (qs[i].url.replace(/#.*$/, '') === qs[j].url.replace(/#.*$/, '') && vary.every((v) => qs[i].headers.get(v) === qs[j].headers.get(v))) throw new DOMException('the same thing is asked for twice', 'InvalidStateError');
      }
      qs.forEach((q, i) => write(this._n, q, rs[i], bodies[i]));
    }
    async put(r, response) {
      need(arguments, 2);
      const q = requestOf(r);
      if (!(response instanceof Response)) throw new TypeError('not a Response');
      fit(q, response);
      if (response.bodyUsed || (response._stream && response._stream.locked)) throw new TypeError('the body has already been read');
      write(this._n, q, response, await bodyOf(response));
    }
    async delete(r, o) { need(arguments, 1); if (r instanceof Request && r.method !== 'GET' && !(o && o.ignoreMethod)) return false; return store('remove', [this._n, ...query(r, o)])[0]; }
    async keys(r, o) {
      if (r instanceof Request && r.method !== 'GET' && !(o && o.ignoreMethod)) return Object.freeze([]);
      return Object.freeze(store('find', r === undefined ? [this._n, null, null, null, null, 'keys'] : [this._n, ...query(r, o), 'keys'])[0].map((e) => new Request(e[0], { method: e[1], headers: e[2] })));
    }
  }
  class CacheStorage {
    constructor(k) { secret(k); }
    async match(r, o) {
      need(arguments, 1);
      if (r instanceof Request && r.method !== 'GET' && !(o && o.ignoreMethod)) return undefined;
      const name = o ? o.cacheName : undefined;
      return found(store('any', [name === undefined ? null : String(name), ...query(r, o)])[0]);
    }
    async has(name) { need(arguments, 1); return store('names', [])[0].includes(String(name)); }
    async open(name) { need(arguments, 1); return new Cache(KEY, store('open', [String(name)])[0]); }
    async delete(name) { need(arguments, 1); return store('drop', [String(name)])[0]; }
    async keys() { return store('names', [])[0]; }
  }
  class StorageManager {
    constructor(k) { secret(k); }
    async estimate() { const [caches, rest, quota] = store('size', [])[0]; return { usage: caches + rest, quota, usageDetails: { caches, other: rest } }; }
    // What sites keep is never thrown away to make room, unless the session is a private one.
    async persisted() { return store('size', [])[0][3]; }
    async persist() { return store('size', [])[0][3]; }
  }

  // ---------------------------------------------------------------- the worker's side
  let mine = null, scope = null;
  const live = new Map();
  // Once the small tasks that are waiting have been done, and those they bring.
  const soon = (f) => { Promise.resolve().then(() => Promise.resolve()).then(f); };
  class ExtendableEvent extends Event {
    constructor(type, init) { super(type, init); def(this, '_n', 0); def(this, '_open', false); def(this, '_ok', true); }
    waitUntil(p) {
      need(arguments, 1);
      if (!this.isTrusted || !this._open) fail('InvalidStateError', 'the event is over');
      this._more(Promise.resolve(p));
    }
    // As long as one of its promises is out, the event goes on, and so does the worker.
    _more(p) {
      this._n++;
      const done = (ok) => { if (!ok) this._ok = false; Promise.resolve().then(() => { this._n--; this._over(); }); };
      p.then(() => done(true), () => done(false));
    }
    _over() { if (this._n === 0 && this._open && !this._running) { this._open = false; if (this._done) this._done(this._ok); } }
  }
  class InstallEvent extends ExtendableEvent {}
  class FetchEvent extends ExtendableEvent {
    constructor(type, init) {
      need(arguments, 2);
      super(type, init);
      if (!(init.request instanceof Request)) throw new TypeError('a FetchEvent needs a request');
      def(this, '_with', { request: init.request, clientId: init.clientId === undefined ? '' : String(init.clientId), resultingClientId: init.resultingClientId === undefined ? '' : String(init.resultingClientId), replacesClientId: init.replacesClientId === undefined ? '' : String(init.replacesClientId), preloadResponse: init.preloadResponse || Promise.resolve(undefined), handled: init.handled || new Promise(() => {}) });
      def(this, '_answer', null);
    }
    get request() { return this._with.request; }
    get clientId() { return this._with.clientId; }
    get resultingClientId() { return this._with.resultingClientId; }
    get replacesClientId() { return this._with.replacesClientId; }
    get preloadResponse() { return this._with.preloadResponse; }
    get handled() { return this._with.handled; }
    respondWith(r) {
      need(arguments, 1);
      if (!this.isTrusted || !this._running || this._answer) fail('InvalidStateError', 'the event is over, or has its answer');
      this.stopImmediatePropagation();
      this._answer = Promise.resolve(r);
      this._more(this._answer);
      this._given(this._answer);
    }
  }
  class ExtendableMessageEvent extends ExtendableEvent {
    constructor(type, init) {
      super(type, init);
      init = init || {};
      def(this, '_with', { data: init.data === undefined ? null : init.data, origin: init.origin === undefined ? '' : String(init.origin), lastEventId: init.lastEventId === undefined ? '' : String(init.lastEventId), source: init.source || null, ports: Object.freeze(Array.from(init.ports || [])) });
    }
    get data() { return this._with.data; } get origin() { return this._with.origin; } get lastEventId() { return this._with.lastEventId; } get source() { return this._with.source; } get ports() { return this._with.ports; }
  }
  class Client {
    constructor(k, c) { secret(k); def(this, '_c', c); }
    get id() { return this._c.id; } get url() { return this._c.url; } get type() { return this._c.type; } get frameType() { return this._c.frame; }
    postMessage(data, opts) {
      need(arguments, 1);
      const p = pack(data, listOf(opts));
      now('tell', [this._c.id, p[0]], ...p.slice(1));
      p.after();
    }
  }
  class WindowClient extends Client {
    get visibilityState() { return this._c.visible ? 'visible' : 'hidden'; } get focused() { return this._c.focused; }
    // Only what the user has done lets a worker bring a window forward, and nothing they do reaches one.
    focus() { return Promise.reject(new DOMException('The user has not asked for it', 'InvalidAccessError')); }
  }
  const clientOf = (c) => (c ? new (c.type === 'window' ? WindowClient : Client)(KEY, c) : undefined);
  class Clients {
    constructor(k) { secret(k); }
    get(id) { need(arguments, 1); return ask('client', [String(id)]).then(clientOf); }
    matchAll(o) {
      return new Promise((resolve) => {
        o = o || {};
        const type = o.type === undefined ? 'window' : String(o.type);
        if (!['window', 'worker', 'sharedworker', 'all'].includes(type)) throw new TypeError('not a type of client: ' + type);
        resolve(Object.freeze(now('clients', [!!o.includeUncontrolled, type]).map(clientOf)));
      });
    }
    claim() { return ask('claim', []).then(() => undefined); }
    openWindow(url) {
      need(arguments, 1);
      const at = parse(url, g.location.href);
      if (at === null || !/^https?:$/.test(at[1])) return Promise.reject(new TypeError('Invalid URL'));
      return Promise.reject(new DOMException('The user has not asked for it', 'InvalidAccessError'));
    }
  }

  // Send an event to the worker's own listeners. `after` is what there is to do once they have run,
  // and `over` hears how its promises came out.
  function run(ev, over, after) {
    ev.isTrusted = true;
    ev._open = true;
    def(ev, '_running', true); def(ev, '_done', over);
    try { dispatch(g, ev); } finally { soon(() => { ev._running = false; if (after) after(); ev._over(); }); }
  }
  // Something has happened, for the worker to see to.
  function happen(m, buffers) {
    const over = (ok) => { live.delete(m.id); now('done', [m.id, ok]); };
    if (m.type === 'fetch') { asked(m, buffers, over); return; }
    let ev;
    if (m.type === 'message') {
      const init = { origin: m.origin, source: m.from.worker ? mine.worker(m.from.worker) : clientOf(m.from.client) };
      let type = 'message';
      try { [init.data, init.ports] = unpack(m.text, buffers); } catch (e) { type = 'messageerror'; }
      ev = new ExtendableMessageEvent(type, init);
    } else ev = new (m.type === 'install' ? InstallEvent : ExtendableEvent)(m.type);
    run(ev, over);
  }
  function asked(m, buffers, over) {
    const q = new Request(m.url + (m.hash === null ? '' : '#' + m.hash), { headers: m.headers });
    const set = { _method: m.method, _mode: m.mode, _credentials: m.credentials, _redirect: m.redirect, _referrer: m.referrer, _destination: m.dest, _cache: m.reload ? 'no-cache' : 'default', _body: m.body ? new Uint8Array(buffers[0]) : null, _reload: m.reload && m.mode === 'navigate' };
    for (const k in set) def(q, k, set[k]);
    q._headers._lock();
    let handled, not, came, failed;
    const init = { request: q, clientId: m.client, resultingClientId: m.resulting, cancelable: true, handled: new Promise((a, b) => { handled = a; not = b; }) };
    init.handled.catch(() => {});
    if (m.preload) { init.preloadResponse = new Promise((a, b) => { came = a; failed = b; }); init.preloadResponse.catch(() => {}); }
    const ev = new FetchEvent('fetch', init);
    const state = { came, failed };
    live.set(m.id, state);
    ev._given = (answer) => {
      now('seen', [m.id, true]);
      const fails = (e) => { now('failed', [m.id, String(e)]); not(new TypeError('the answer was not one')); };
      ev._more(answer.then(async (r) => {
        if (!(r instanceof Response)) throw new TypeError('the service worker did not answer with a Response');
        if (r.type === 'error') throw new TypeError('the service worker answered with an error');
        if (r.bodyUsed || (r._stream && r._stream.locked)) throw new TypeError('the body of the answer has already been read');
        const hidden = r._hidden || null;
        const body = hidden ? null : await bodyOf(r);
        now('respond', [m.id, hidden, r._status, r._statusText, r._type, r._url, r._redirected, Array.from(r._headers)], body ? bufferOf(body) : new ArrayBuffer(0));
        handled();
      }).catch(fails));
    };
    run(ev, over, () => {
      if (ev._answer) return;
      if (ev.defaultPrevented) { now('failed', [m.id, 'the service worker prevented it']); not(new TypeError('it was prevented')); return; }
      now('seen', [m.id, false]);
      handled();
    });
  }
  // What was asked of the network while the worker started.
  function arrivedAhead(m, buffers) {
    const e = live.get(m.id);
    if (!e || !e.came) return;
    if (m.e) { e.failed(new TypeError(m.e)); return; }
    const headers = JSON.parse(m.r[4]), aside = (n) => (headers.find((h) => h[0] === n) || [])[1];
    e.came(I.fetched({ status: m.r[0], type: m.r[1], bytes: new Uint8Array(buffers[0]), url: m.r[3], headers: headers.filter((h) => h[0][0] !== ':'), kind: aside(':type'), hidden: +aside(':hidden') || 0 }, m.r[3]));
  }

  // This thread is a service worker.
  function become(url) {
    for (const k of ['XMLHttpRequest', 'XMLHttpRequestUpload', 'XMLHttpRequestEventTarget', 'Worker', 'DedicatedWorkerGlobalScope', 'postMessage', 'close', 'name', 'onmessage', 'onmessageerror']) delete g[k];
    for (const k of ['createObjectURL', 'revokeObjectURL']) delete g.URL[k];
    class ServiceWorkerGlobalScope extends g.WorkerGlobalScope {}
    Object.setPrototypeOf(g, ServiceWorkerGlobalScope.prototype);
    mine = new Book(0);
    const names = { ServiceWorkerGlobalScope, ExtendableEvent, InstallEvent, FetchEvent, ExtendableMessageEvent, Client, WindowClient, Clients, ServiceWorker, ServiceWorkerRegistration, NavigationPreloadManager };
    for (const k in names) {
      def(g, k, names[k]);
      Object.defineProperty(names[k].prototype, Symbol.toStringTag, { value: k, configurable: true });
    }
    const me = now('me', []);
    const self = mine.worker(me.worker), registration = mine.registration(me.reg), clients = new Clients(KEY);
    for (const [k, v] of [['clients', clients], ['registration', registration], ['serviceWorker', self]]) Object.defineProperty(g, k, { get: () => v, enumerable: true, configurable: true });
    def(g, 'skipWaiting', () => ask('skip', []).then(() => undefined));
    for (const k of ['install', 'activate', 'fetch', 'message', 'messageerror']) g['on' + k] = null;
    def(g, 'importScripts', (...list) => {
      if (scope === 'module') throw new TypeError('a module brings in others with import');
      for (const u of list.map((u) => parse(u, url))) {
        if (u === null) fail('SyntaxError', 'not an address');
        if (!I.cspAsk('script-url', u[0], null, false)) fail('NetworkError', 'the policy of the service worker does not allow the script: ' + u[0]);
        const r = transfer(u[0], 'GET', [], null, 'script', 'include');
        if (r === null) fail('NetworkError', 'the script could not be loaded: ' + u[0]);
        N.runIn(g, decodeText(r), u[0]);
      }
    });
  }
  g.__runService = (code, url, module) => {
    delete g.__runService;
    const listens = () => typeof g.onfetch === 'function' || I.listens(g, 'fetch');
    const ran = () => now('ran', [true, listens()]), not = (e) => now('ran', [false, false, String(e && e.message !== undefined ? (e.name || 'Error') + ': ' + e.message : e)]);
    scope = module ? 'module' : 'classic';
    try {
      if (!module) { N.runIn(g, code, url); ran(); return; }
      const p = N.module(code, url, null);
      if (p && p.then) p.then(ran, not); else ran();
    } catch (e) { not(e); }
  };

  const caches = new CacheStorage(KEY);
  // Those of a frame that is held apart from its origin: every way to them is closed.
  const closed = new CacheStorage(KEY);
  for (const k of ['match', 'has', 'open', 'delete', 'keys']) def(closed, k, () => Promise.reject(new DOMException('This frame is held apart from its origin', 'SecurityError')));
  I.service = { closed, hear, container, become, storage: new StorageManager(KEY), names: { caches, Cache, CacheStorage, StorageManager, ServiceWorker, ServiceWorkerContainer, ServiceWorkerRegistration, NavigationPreloadManager } };
  const names = I.service.names;
  for (const k in names) if (k !== 'caches') Object.defineProperty(names[k].prototype, Symbol.toStringTag, { value: k, configurable: true });
})(globalThis);
