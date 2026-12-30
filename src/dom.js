// The DOM API, written on top of the native node primitives (see js.rs).
(function (g) {
  const N = {};
  for (const k of ['type', 'name', 'parent', 'children', 'data', 'setData', 'text', 'getAttr', 'setAttr', 'removeAttr', 'attrNames',
    'create', 'insert', 'remove', 'clone', 'parse', 'serialize', 'query', 'matches', 'log', 'now', 'env', 'resolve', 'fetch', 'computed', 'loadDoc', 'checked', 'setChecked', 'doctype', 'ns', 'parseDoc', 'setSheet', 'navigate', 'scrollTo', 'extGet', 'extSet', 'value', 'setValue', 'resetValue', 'validity', 'custom', 'setCustom', 'rect']) {
    N[k] = g['__' + k];
    try { delete g['__' + k]; } catch (e) { /* stays as a harmless global */ }
  }
  const ID = Symbol('node');
  const HTML_NS = 'http://www.w3.org/1999/xhtml';
  const SVG_NS = 'http://www.w3.org/2000/svg';
  const cache = new Map();
  let ver = 0; // bumped on every tree mutation; live collections recompute when it changes
  const def = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: false });
  const lower = (s) => String(s).toLowerCase();
  // ---------------------------------------------------------------- errors
  const CODES = { IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4, InvalidCharacterError: 5, NoModificationAllowedError: 7,
    NotFoundError: 8, NotSupportedError: 9, InUseAttributeError: 10, InvalidStateError: 11, SyntaxError: 12, InvalidModificationError: 13,
    NamespaceError: 14, InvalidAccessError: 15, TypeMismatchError: 17, SecurityError: 18, NetworkError: 19, AbortError: 20,
    URLMismatchError: 21, QuotaExceededError: 22, TimeoutError: 23, InvalidNodeTypeError: 24, DataCloneError: 25 };
  class DOMException extends Error {
    constructor(message, name) {
      super(message);
      def(this, 'name', name || 'Error');
      def(this, 'code', CODES[name] || 0);
    }
  }
  const CONST = { INDEX_SIZE_ERR: 1, DOMSTRING_SIZE_ERR: 2, HIERARCHY_REQUEST_ERR: 3, WRONG_DOCUMENT_ERR: 4, INVALID_CHARACTER_ERR: 5,
    NO_DATA_ALLOWED_ERR: 6, NO_MODIFICATION_ALLOWED_ERR: 7, NOT_FOUND_ERR: 8, NOT_SUPPORTED_ERR: 9, INUSE_ATTRIBUTE_ERR: 10,
    INVALID_STATE_ERR: 11, SYNTAX_ERR: 12, INVALID_MODIFICATION_ERR: 13, NAMESPACE_ERR: 14, INVALID_ACCESS_ERR: 15,
    VALIDATION_ERR: 16, TYPE_MISMATCH_ERR: 17, SECURITY_ERR: 18, NETWORK_ERR: 19, ABORT_ERR: 20, URL_MISMATCH_ERR: 21, QUOTA_EXCEEDED_ERR: 22,
    TIMEOUT_ERR: 23, INVALID_NODE_TYPE_ERR: 24, DATA_CLONE_ERR: 25 };
  for (const k in CONST) { DOMException[k] = CONST[k]; DOMException.prototype[k] = CONST[k]; }
  const fail = (name, msg) => { throw new DOMException(msg || name, name); };
  // ---------------------------------------------------------------- events
  const listeners = new WeakMap();
  class Event {
    constructor(type, init) {
      if (arguments.length === 0) throw new TypeError('Event needs a type');
      init = init || {};
      this.type = String(type);
      this.bubbles = !!init.bubbles;
      this.cancelable = !!init.cancelable;
      this.composed = !!init.composed;
      this.target = null; this.currentTarget = null; this.eventPhase = 0;
      this.defaultPrevented = false; this.isTrusted = false; this.timeStamp = N.now();
      def(this, '_stop', false); def(this, '_stopNow', false); def(this, '_dispatching', false); def(this, '_init', true);
    }
    initEvent(type, bubbles, cancelable) {
      if (this._dispatching) return;
      this.type = String(type); this.bubbles = !!bubbles; this.cancelable = !!cancelable;
      this.defaultPrevented = false; this._init = true;
    }
    stopPropagation() { this._stop = true; }
    stopImmediatePropagation() { this._stop = true; this._stopNow = true; }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    get returnValue() { return !this.defaultPrevented; }
    set returnValue(v) { if (!v) this.preventDefault(); }
    get srcElement() { return this.target; }
    get cancelBubble() { return this._stop; }
    set cancelBubble(v) { if (v) this._stop = true; }
    composedPath() { return this._path ? this._path.slice() : []; }
  }
  Object.assign(Event, { NONE: 0, CAPTURING_PHASE: 1, AT_TARGET: 2, BUBBLING_PHASE: 3 });
  Object.assign(Event.prototype, { NONE: 0, CAPTURING_PHASE: 1, AT_TARGET: 2, BUBBLING_PHASE: 3 });
  class CustomEvent extends Event {
    constructor(type, init) { super(type, init); this.detail = init && 'detail' in init ? init.detail : null; }
    initCustomEvent(type, bubbles, cancelable, detail) { this.initEvent(type, bubbles, cancelable); this.detail = detail; }
  }
  class UIEvent extends Event {
    constructor(type, init) { super(type, init); this.view = (init && init.view) || null; this.detail = (init && init.detail) || 0; }
    initUIEvent(type, bubbles, cancelable, view, detail) { this.initEvent(type, bubbles, cancelable); this.view = view; this.detail = detail; }
  }
  class MouseEvent extends UIEvent {
    constructor(type, init) {
      super(type, init); init = init || {};
      for (const k of ['screenX', 'screenY', 'clientX', 'clientY', 'button', 'buttons']) this[k] = init[k] || 0;
      for (const k of ['ctrlKey', 'shiftKey', 'altKey', 'metaKey']) this[k] = !!init[k];
      this.relatedTarget = init.relatedTarget || null;
    }
    initMouseEvent(type, bubbles, cancelable, view, detail, sx, sy, cx, cy, ctrl, alt, shift, meta, button, related) {
      this.initUIEvent(type, bubbles, cancelable, view, detail);
      Object.assign(this, { screenX: sx, screenY: sy, clientX: cx, clientY: cy, ctrlKey: !!ctrl, altKey: !!alt, shiftKey: !!shift, metaKey: !!meta, button: button, relatedTarget: related });
    }
  }
  class KeyboardEvent extends UIEvent {
    constructor(type, init) {
      super(type, init); init = init || {};
      this.key = init.key || ''; this.code = init.code || ''; this.keyCode = init.keyCode || 0;
      for (const k of ['ctrlKey', 'shiftKey', 'altKey', 'metaKey', 'repeat']) this[k] = !!init[k];
    }
  }
  function report(e) {
    try { console.error('Uncaught ' + (e && e.stack ? e.stack : e) + (e && e.message && !(e instanceof Error) ? ' ' + e.message : '')); } catch (x) { /* nothing more to do */ }
  }
  function invoke(cur, ev, capturePhase) {
    const map = listeners.get(cur);
    const list = map && map.get(ev.type);
    ev.currentTarget = cur;
    // The handler set with an on<event> property or attribute runs with the listeners, on target and bubble.
    if (!capturePhase) {
      let h = cur['on' + ev.type];
      if (h === undefined && cur[ID] !== undefined && N.type(cur[ID]) === 1 && !HANDLERS.includes(ev.type)) {
        const src = N.getAttr(cur[ID], 'on' + ev.type);
        if (src !== null) { try { h = new Function('event', src); } catch (e) { report(e); } }
      }
      if (typeof h === 'function') {
        try { if (h.call(cur, ev) === false) ev.preventDefault(); } catch (e) { report(e); }
      }
    }
    if (!list) return;
    for (const l of list.slice()) {
      if (l.removed || ev._stopNow) continue;
      if (ev.eventPhase !== 2 && l.capture !== capturePhase) continue;
      if (l.once) removeListener(cur, ev.type, l.fn, l.capture);
      try {
        if (typeof l.fn === 'function') l.fn.call(cur, ev);
        else if (l.fn && typeof l.fn.handleEvent === 'function') l.fn.handleEvent(ev);
      } catch (e) { report(e); }
    }
  }
  function removeListener(t, type, fn, capture) {
    const map = listeners.get(t);
    const list = map && map.get(type);
    if (!list) return;
    const i = list.findIndex((l) => l.fn === fn && l.capture === capture);
    if (i >= 0) { list[i].removed = true; list.splice(i, 1); }
  }
  function dispatch(target, ev) {
    if (!(ev instanceof Event)) throw new TypeError('not an Event');
    if (ev._dispatching || !ev._init) fail('InvalidStateError');
    ev._dispatching = true; ev._stop = false; ev._stopNow = false;
    ev.target = target;
    const path = [];
    if (target[ID] !== undefined) {
      let p = N.parent(target[ID]);
      while (p !== null) { path.push(wrap(p)); p = N.parent(p); }
      if (path.length && path[path.length - 1] === document && ev.type !== 'load') path.push(g);
      else if (target === document && ev.type !== 'load') path.push(g);
    }
    def(ev, '_path', [target].concat(path));
    ev.eventPhase = 1;
    for (let i = path.length - 1; i >= 0 && !ev._stop; i--) invoke(path[i], ev, true);
    if (!ev._stop) { ev.eventPhase = 2; invoke(target, ev, false); }
    if (ev.bubbles) {
      ev.eventPhase = 3;
      for (let i = 0; i < path.length && !ev._stop; i++) invoke(path[i], ev, false);
    }
    ev.eventPhase = 0; ev.currentTarget = null; ev._dispatching = false;
    return !ev.defaultPrevented;
  }
  class EventTarget {
    addEventListener(type, fn, opts) {
      if (fn === null || fn === undefined) return;
      const capture = typeof opts === 'object' && opts !== null ? !!opts.capture : !!opts;
      const self = this === undefined || this === null ? g : this;
      let map = listeners.get(self);
      if (!map) { map = new Map(); listeners.set(self, map); }
      type = String(type);
      let list = map.get(type);
      if (!list) { list = []; map.set(type, list); }
      if (list.some((l) => l.fn === fn && l.capture === capture)) return;
      list.push({ fn, capture, once: typeof opts === 'object' && opts !== null && !!opts.once, removed: false });
    }
    removeEventListener(type, fn, opts) {
      const capture = typeof opts === 'object' && opts !== null ? !!opts.capture : !!opts;
      removeListener(this === undefined || this === null ? g : this, String(type), fn, capture);
    }
    dispatchEvent(ev) { return dispatch(this === undefined || this === null ? g : this, ev); }
  }
  // ---------------------------------------------------------------- collections
  const index = (k) => (typeof k === 'string' && /^(0|[1-9]\d*)$/.test(k) ? +k : -1);
  // With `ids` set, compute() returns node ids and wrappers are made only for the entries that are read.
  function live(compute, proto, named, ids) {
    let list = null, at = -1, raw = null, rawAt = -1;
    const rawNow = () => { if (rawAt !== ver) { raw = compute(); rawAt = ver; } return raw; };
    const cur = () => { if (at !== ver) { list = ids ? rawNow().map(wrap) : compute(); at = ver; } return list; };
    return new Proxy(Object.create(proto), {
      get(t, k, r) {
        if (k === 'length') return ids ? rawNow().length : cur().length;
        const i = index(k);
        if (i >= 0) return ids ? (i < rawNow().length ? wrap(raw[i]) : undefined) : cur()[i];
        if (k in t || typeof k !== 'string') return Reflect.get(t, k, r);
        return named ? named(cur(), k) : undefined;
      },
      has(t, k) { const i = index(k); return i >= 0 ? i < cur().length : k === 'length' || k in t || !!(named && typeof k === 'string' && named(cur(), k)); },
      ownKeys() { return cur().map((_, i) => String(i)); },
      getOwnPropertyDescriptor(t, k) {
        const i = index(k);
        return i >= 0 && i < cur().length ? { value: cur()[i], writable: false, enumerable: true, configurable: true } : undefined;
      },
      set() { return true; },
    });
  }
  class NodeList {
    item(i) { const v = this[i >>> 0]; return v === undefined ? null : v; }
    forEach(f, self) { for (let i = 0; i < this.length; i++) f.call(self, this[i], i, this); }
    *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this[i]; }
    values() { return this[Symbol.iterator](); }
    *keys() { for (let i = 0; i < this.length; i++) yield i; }
    *entries() { for (let i = 0; i < this.length; i++) yield [i, this[i]]; }
  }
  class HTMLCollection {
    item(i) { const v = this[i >>> 0]; return v === undefined ? null : v; }
    namedItem(name) { for (let i = 0; i < this.length; i++) { const e = this[i]; if (e.id === name || e.getAttribute('name') === name) return e; } return null; }
    *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this[i]; }
  }
  const byName = (list, k) => list.find((e) => e.id === k || e.getAttribute('name') === k);
  const nodes = (ids) => ids.map(wrap);
  const staticList = (arr) => { const l = Object.create(NodeList.prototype); arr.forEach((v, i) => { l[i] = v; }); def(l, 'length', arr.length); return l; };
  // ---------------------------------------------------------------- tree mutation
  const iterators = [];
  let booted = false;
  // Scripts added to the document by other scripts run asynchronously, in insertion order.
  function runScript(el) {
    const kind = lower(el.getAttribute('type') || '');
    if (kind && !/javascript|ecmascript/.test(kind)) return;
    let code = null;
    const src = el.getAttribute('src');
    if (src !== null) { const r = N.fetch(src); if (r !== null) code = r[2]; } else code = el.textContent;
    if (code === null) { dispatch(el, new Event('error')); return; }
    const prev = currentScript;
    currentScript = el;
    try { (0, eval)(code); } catch (e) { report(e); }
    currentScript = prev;
    if (src !== null) dispatch(el, new Event('load'));
  }
  const typeOf = (n) => N.type(n[ID]);
  function isNode(n) { return n !== null && typeof n === 'object' && n[ID] !== undefined; }
  function ancestorOrSelf(a, b) { // is a an inclusive ancestor of b
    for (let p = b[ID]; p !== null; p = N.parent(p)) if (p === a[ID]) return true;
    return false;
  }
  function checkInsert(parent, node, before) {
    const pt = typeOf(parent);
    if (pt !== 1 && pt !== 9 && pt !== 11) fail('HierarchyRequestError');
    if (!isNode(node)) throw new TypeError('not a Node');
    // Only a node with children (or the parent itself) can contain the parent.
    if (node === parent || (N.children(node[ID]).length && ancestorOrSelf(node, parent))) fail('HierarchyRequestError');
    if (before && N.parent(before[ID]) !== parent[ID]) fail('NotFoundError');
    const nt = typeOf(node);
    if (nt === 9) fail('HierarchyRequestError');
    if (pt === 9) {
      if (nt === 3) fail('HierarchyRequestError');
      const kids = N.children(parent[ID]).filter((c) => c !== node[ID]);
      const incoming = nt === 11 ? N.children(node[ID]) : [node[ID]];
      if (incoming.some((c) => N.type(c) === 3)) fail('HierarchyRequestError');
      const els = incoming.filter((c) => N.type(c) === 1).length;
      if (els > 1 || (els === 1 && kids.some((c) => N.type(c) === 1))) fail('HierarchyRequestError');
      if (nt === 10 && kids.some((c) => N.type(c) === 10)) fail('HierarchyRequestError');
    } else if (nt === 10) fail('HierarchyRequestError');
  }
  const ranges = [];
  const indexOf = (n) => siblings(n).indexOf(n[ID]);
  const nodeLen = (n) => { const t = typeOf(n); return t === 3 || t === 8 ? N.data(n[ID]).length : t === 10 ? 0 : N.children(n[ID]).length; };
  // Keep iterators and live ranges valid when a node is about to leave its parent.
  function removing(id) {
    for (const it of iterators) it._removing(id);
    if (!ranges.length) return;
    const node = wrap(id), parent = wrap(N.parent(id)), i = N.children(parent[ID]).indexOf(id);
    for (const r of ranges) {
      for (const end of ['s', 'e']) {
        if (ancestorOrSelf(node, r[end + 'c'])) { r[end + 'c'] = parent; r[end + 'o'] = i; } else if (r[end + 'c'] === parent && r[end + 'o'] > i) r[end + 'o']--;
      }
    }
  }
  function inserting(parent, ref, count) {
    if (!ranges.length) return;
    const i = ref === null ? N.children(parent[ID]).length : N.children(parent[ID]).indexOf(ref);
    for (const r of ranges) for (const end of ['s', 'e']) if (r[end + 'c'] === parent && r[end + 'o'] > i) r[end + 'o'] += count;
  }
  // Replace `count` characters at `offset` in a text or comment node, keeping ranges in step.
  function replaceData(node, offset, count, data) {
    const d = N.data(node[ID]);
    if (offset > d.length) fail('IndexSizeError');
    count = Math.min(count, d.length - offset);
    N.setData(node[ID], d.slice(0, offset) + data + d.slice(offset + count));
    ver++;
    for (const r of ranges) {
      for (const end of ['s', 'e']) {
        if (r[end + 'c'] !== node) continue;
        const o = r[end + 'o'];
        if (o > offset && o <= offset + count) r[end + 'o'] = offset; else if (o > offset + count) r[end + 'o'] = o + data.length - count;
      }
    }
  }
  function loadFrame(el) {
    if (el._ran) return;
    def(el, '_ran', true);
    addTimer(() => { if (el.contentDocument) dispatch(el, new Event('load')); }, 0, [], false);
  }
  // An attribute changed: a frame whose address changes after it has loaded loads again.
  function attrChanged(el, attr) {
    const tag = N.name(el[ID]);
    if (!((attr === 'src' && tag === 'iframe') || (attr === 'data' && tag === 'object'))) return;
    if (el._cdoc === undefined && !el._ran) return;
    delete el._cdoc; delete el._ran;
    if (ancestorOrSelf(document, el)) loadFrame(el);
  }
  // Scripts in a frame's document run with that frame's window and document in scope.
  function runFrameScripts(doc) {
    const view = doc._view;
    if (!view) return;
    for (const id of N.query(doc[ID], 'script', false) || []) {
      const el = wrap(id);
      if (el._ran || N.ns(id) !== null) continue;
      def(el, '_ran', true);
      const kind = lower(el.getAttribute('type') || '');
      if (kind && !/javascript|ecmascript/.test(kind)) continue;
      const src = el.getAttribute('src');
      let code = el.textContent;
      if (src !== null) { const r = N.fetch(src); if (r === null) continue; code = r[2]; }
      try { new Function('window', 'self', 'document', 'parent', 'top', 'frames', 'frameElement', code).call(view, view, view, doc, view.parent, view.top, view, view.frameElement); } catch (e) { report(e); }
    }
  }
  function insert(parent, node, before) {
    checkInsert(parent, node, before || null);
    if (before === node) before = node.nextSibling;
    const ref = before ? before[ID] : null;
    const moved = typeOf(node) === 11 ? N.children(node[ID]) : [node[ID]];
    if (typeOf(node) === 11) {
      inserting(parent, ref, moved.length);
      for (const c of moved) N.insert(parent[ID], c, ref);
    } else {
      if (N.parent(node[ID]) !== null) removing(node[ID]);
      inserting(parent, ref, 1);
      N.insert(parent[ID], node[ID], ref);
    }
    ver++;
    if (ancestorOrSelf(document, parent)) {
      for (const m of moved) {
        if (N.type(m) !== 1) continue;
        const inner = N.children(m).length ? N.query(m, 'script, iframe, object', false) || [] : [];
        for (const s of [m].concat(inner)) {
          const el = wrap(s), tag = N.name(s);
          if (tag === 'script') { if (!el._ran) { def(el, '_ran', true); addTimer(() => runScript(el), 0, [], false); } } else if (tag === 'iframe' || tag === 'object') loadFrame(el);
        }
      }
    }
    return node;
  }
  function remove(node) {
    if (N.parent(node[ID]) === null) return;
    removing(node[ID]);
    N.remove(node[ID]);
    ver++;
  }
  function toNode(v) { return isNode(v) ? v : document.createTextNode(String(v)); }
  function toFragment(items) {
    if (items.length === 1) return toNode(items[0]);
    const f = document.createDocumentFragment();
    for (const i of items) f.appendChild(toNode(i));
    return f;
  }
  const siblings = (n) => { const p = N.parent(n[ID]); return p === null ? [] : N.children(p); };
  // ---------------------------------------------------------------- Node
  class Node extends EventTarget {
    get nodeType() { return typeOf(this); }
    get nodeName() {
      switch (typeOf(this)) {
        case 1: return this.tagName;
        case 3: return '#text';
        case 8: return '#comment';
        case 9: return '#document';
        case 10: return N.name(this[ID]);
        default: return '#document-fragment';
      }
    }
    get nodeValue() { const t = typeOf(this); return t === 3 || t === 8 ? N.data(this[ID]) : null; }
    set nodeValue(v) { const t = typeOf(this); if (t === 3 || t === 8) replaceData(this, 0, Infinity, v === null ? '' : String(v)); }
    get textContent() { const t = typeOf(this); return t === 9 || t === 10 ? null : t === 3 || t === 8 ? N.data(this[ID]) : N.text(this[ID]); }
    set textContent(v) {
      const t = typeOf(this);
      v = v === null || v === undefined ? '' : String(v);
      if (t === 3 || t === 8) { replaceData(this, 0, Infinity, v); return; }
      if (t !== 1 && t !== 11) return;
      for (const c of N.children(this[ID])) remove(wrap(c));
      // A new text node under an element needs none of the hierarchy checks.
      if (v !== '') { inserting(this, null, 1); N.insert(this[ID], N.create(3, v), null); ver++; }
    }
    get parentNode() { return wrap(N.parent(this[ID])); }
    get parentElement() { const p = N.parent(this[ID]); return p !== null && N.type(p) === 1 ? wrap(p) : null; }
    get childNodes() {
      if (!this._childNodes) def(this, '_childNodes', live(() => N.children(this[ID]), NodeList.prototype, undefined, true));
      return this._childNodes;
    }
    get firstChild() { const c = N.children(this[ID]); return c.length ? wrap(c[0]) : null; }
    get lastChild() { const c = N.children(this[ID]); return c.length ? wrap(c[c.length - 1]) : null; }
    get previousSibling() { const s = siblings(this), i = s.indexOf(this[ID]); return i > 0 ? wrap(s[i - 1]) : null; }
    get nextSibling() { const s = siblings(this), i = s.indexOf(this[ID]); return i >= 0 && i + 1 < s.length ? wrap(s[i + 1]) : null; }
    get ownerDocument() {
      if (typeOf(this) === 9) return null;
      let r = this[ID];
      for (let p = N.parent(r); p !== null; p = N.parent(r)) r = p;
      return N.type(r) === 9 ? wrap(r) : wrap(r)._doc || document;
    }
    get isConnected() { return ancestorOrSelf(document, this); }
    get baseURI() { return N.env('url'); }
    getRootNode() { let n = this[ID]; for (let p = N.parent(n); p !== null; p = N.parent(n)) n = p; return wrap(n); }
    hasChildNodes() { return N.children(this[ID]).length > 0; }
    appendChild(n) { return insert(this, n, null); }
    insertBefore(n, ref) { if (arguments.length < 2) throw new TypeError('2 arguments required'); return insert(this, n, ref || null); }
    removeChild(n) {
      if (!isNode(n)) throw new TypeError('not a Node');
      if (N.parent(n[ID]) !== this[ID]) fail('NotFoundError');
      remove(n);
      return n;
    }
    replaceChild(n, old) {
      if (!isNode(old)) throw new TypeError('not a Node');
      if (N.parent(old[ID]) !== this[ID]) fail('NotFoundError');
      if (n === old) return old;
      const next = old.nextSibling === n ? n.nextSibling : old.nextSibling;
      const pt = typeOf(this);
      if (pt === 9) { N.remove(old[ID]); try { checkInsert(this, n, next); } finally { N.insert(this[ID], old[ID], next ? next[ID] : null); } }
      else checkInsert(this, n, next);
      remove(old);
      insert(this, n, next);
      return old;
    }
    cloneNode(deep) {
      const c = wrap(N.clone(this[ID], !!deep));
      if (this._ns !== undefined) def(c, '_ns', this._ns);
      return c;
    }
    contains(o) { return isNode(o) && ancestorOrSelf(this, o); }
    isSameNode(o) { return o === this; }
    isEqualNode(o) {
      if (!isNode(o) || typeOf(o) !== typeOf(this)) return false;
      const t = typeOf(this);
      if (t === 3 || t === 8) return N.data(this[ID]) === N.data(o[ID]);
      if (t === 10) return this.name === o.name;
      if (t === 1) {
        if (this.localName !== o.localName || this.namespaceURI !== o.namespaceURI) return false;
        const a = N.attrNames(this[ID]), b = N.attrNames(o[ID]);
        if (a.length !== b.length) return false;
        for (const k of a) if (N.getAttr(this[ID], k) !== N.getAttr(o[ID], k)) return false;
      }
      const x = N.children(this[ID]), y = N.children(o[ID]);
      if (x.length !== y.length) return false;
      for (let i = 0; i < x.length; i++) if (!wrap(x[i]).isEqualNode(wrap(y[i]))) return false;
      return true;
    }
    compareDocumentPosition(o) {
      if (o === this) return 0;
      const chain = (n) => { const c = []; for (let p = n[ID]; p !== null; p = N.parent(p)) c.unshift(p); return c; };
      const a = chain(this), b = chain(o);
      if (a[0] !== b[0]) return 1 | 32 | (this[ID] < o[ID] ? 4 : 2);
      let i = 0;
      while (i < a.length && i < b.length && a[i] === b[i]) i++;
      if (i === a.length) return 16 | 4; // other is a descendant: contained by, following
      if (i === b.length) return 8 | 2;
      const kids = N.children(a[i - 1]);
      return kids.indexOf(a[i]) < kids.indexOf(b[i]) ? 4 : 2;
    }
    normalize() {
      for (const c of N.children(this[ID])) {
        const t = N.type(c);
        if (t === 1) wrap(c).normalize();
        if (t !== 3) continue;
        if (N.parent(c) === null) continue;
        const kids = N.children(this[ID]);
        let i = kids.indexOf(c) + 1, data = N.data(c);
        while (i < kids.length && N.type(kids[i]) === 3) { data += N.data(kids[i]); remove(wrap(kids[i])); i++; }
        if (data === '') remove(wrap(c)); else N.setData(c, data);
      }
      ver++;
    }
    lookupNamespaceURI(prefix) { return prefix === null || prefix === '' ? HTML_NS : null; }
    isDefaultNamespace(ns) { return ns === HTML_NS; }
  }
  const NODE_CONST = { ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, ENTITY_REFERENCE_NODE: 5, ENTITY_NODE: 6,
    PROCESSING_INSTRUCTION_NODE: 7, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11, NOTATION_NODE: 12,
    DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8,
    DOCUMENT_POSITION_CONTAINED_BY: 16, DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC: 32 };
  for (const k in NODE_CONST) { Node[k] = NODE_CONST[k]; Node.prototype[k] = NODE_CONST[k]; }
  // Methods shared by nodes that can have element children or siblings.
  const ParentNode = {
    children() {
      if (!this._children) def(this, '_children', live(() => N.children(this[ID], true), HTMLCollection.prototype, byName, true));
      return this._children;
    },
    firstElementChild() { const c = N.children(this[ID], true); return c.length ? wrap(c[0]) : null; },
    lastElementChild() { const c = N.children(this[ID], true); return c.length ? wrap(c[c.length - 1]) : null; },
    childElementCount() { return N.children(this[ID], true).length; },
  };
  const ParentMethods = {
    append(...items) { insert(this, toFragment(items), null); },
    prepend(...items) { insert(this, toFragment(items), this.firstChild); },
    replaceChildren(...items) { for (const c of N.children(this[ID])) remove(wrap(c)); insert(this, toFragment(items), null); },
    querySelector(sel) {
      const r = N.query(this[ID], String(sel), true);
      if (r === null) fail('SyntaxError', 'invalid selector: ' + sel);
      return r.length ? wrap(r[0]) : null;
    },
    querySelectorAll(sel) {
      const r = N.query(this[ID], String(sel), false);
      if (r === null) fail('SyntaxError', 'invalid selector: ' + sel);
      return staticList(nodes(r));
    },
    getElementsByTagName(name) {
      name = String(name);
      const sel = name === '*' ? '*' : lower(name);
      return live(() => N.query(this[ID], sel, false) || [], HTMLCollection.prototype, byName, true);
    },
    getElementsByTagNameNS(ns, name) { return this.getElementsByTagName(name); },
    getElementsByClassName(names) {
      const list = String(names).split(/\s+/).filter(Boolean);
      // Plain class names go to the native selector matcher; unusual ones are compared here.
      const sel = list.every((n) => /^[A-Za-z_][\w-]*$/.test(n)) ? list.map((n) => '.' + n).join('') : null;
      return live(() => (!list.length ? [] : sel ? nodes(N.query(this[ID], sel, false) || [])
        : nodes(N.query(this[ID], '*', false)).filter((e) => { const c = e.className.split(/\s+/); return list.every((n) => c.includes(n)); })), HTMLCollection.prototype, byName);
    },
  };
  const ChildMethods = {
    remove() { remove(this); },
    before(...items) { const p = this.parentNode; if (p) insert(p, toFragment(items), this); },
    after(...items) { const p = this.parentNode; if (p) insert(p, toFragment(items), this.nextSibling); },
    replaceWith(...items) { const p = this.parentNode; if (p) { const next = this.nextSibling; remove(this); insert(p, toFragment(items), next); } },
  };
  const SiblingGetters = {
    previousElementSibling() { const s = siblings(this); for (let i = s.indexOf(this[ID]) - 1; i >= 0; i--) if (N.type(s[i]) === 1) return wrap(s[i]); return null; },
    nextElementSibling() { const s = siblings(this); const at = s.indexOf(this[ID]); if (at < 0) return null; for (let i = at + 1; i < s.length; i++) if (N.type(s[i]) === 1) return wrap(s[i]); return null; },
  };
  function mixin(cls, getters, methods) {
    for (const k in getters || {}) Object.defineProperty(cls.prototype, k, { get: getters[k], configurable: true, enumerable: true });
    for (const k in methods || {}) def(cls.prototype, k, methods[k]);
  }
  // ---------------------------------------------------------------- character data
  class CharacterData extends Node {
    get data() { return N.data(this[ID]); }
    set data(v) { replaceData(this, 0, Infinity, v === null ? '' : String(v)); }
    get length() { return N.data(this[ID]).length; }
    substringData(o, c) { const d = this.data; if (arguments.length < 2) throw new TypeError('2 arguments required'); o >>>= 0; if (o > d.length) fail('IndexSizeError'); return d.substr(o, c >>> 0); }
    appendData(s) { replaceData(this, this.length, 0, String(s)); }
    insertData(o, s) { replaceData(this, o >>> 0, 0, String(s)); }
    deleteData(o, c) { replaceData(this, o >>> 0, c >>> 0, ''); }
    replaceData(o, c, s) { replaceData(this, o >>> 0, c >>> 0, String(s)); }
  }
  mixin(CharacterData, SiblingGetters, ChildMethods);
  class Text extends CharacterData {
    splitText(o) {
      const d = this.data; o >>>= 0;
      if (o > d.length) fail('IndexSizeError');
      const rest = wrap(N.create(3, d.slice(o)));
      const p = this.parentNode;
      if (p) {
        insert(p, rest, this.nextSibling);
        const at = indexOf(this);
        for (const r of ranges) {
          for (const end of ['s', 'e']) {
            if (r[end + 'c'] === this && r[end + 'o'] > o) { r[end + 'c'] = rest; r[end + 'o'] -= o; } else if (r[end + 'c'] === p && r[end + 'o'] === at + 1) r[end + 'o']++;
          }
        }
      }
      replaceData(this, o, d.length - o, '');
      return rest;
    }
    get wholeText() {
      const s = siblings(this); let i = s.indexOf(this[ID]), j = i;
      if (i < 0) return this.data;
      while (i > 0 && N.type(s[i - 1]) === 3) i--;
      while (j + 1 < s.length && N.type(s[j + 1]) === 3) j++;
      return s.slice(i, j + 1).map((c) => N.data(c)).join('');
    }
  }
  class Comment extends CharacterData {}
  class DocumentType extends Node {
    get name() { return N.name(this[ID]); }
    _ids() {
      if (this._public === undefined) {
        const m = /^\S+\s+(?:PUBLIC\s+(?:"([^"]*)"|'([^']*)')|SYSTEM)\s*(?:"([^"]*)"|'([^']*)')?/i.exec(N.doctype(this[ID]) || '') || [];
        def(this, '_public', m[1] || m[2] || ''); def(this, '_system', m[3] || m[4] || '');
      }
      return this;
    }
    get publicId() { return this._ids()._public; }
    get systemId() { return this._ids()._system; }
    get internalSubset() { return null; }
  }
  mixin(DocumentType, null, ChildMethods);
  class DocumentFragment extends Node {
    getElementById(id) { return this.querySelector('[id="' + String(id).replace(/["\\]/g, '\\$&') + '"]'); }
  }
  mixin(DocumentFragment, ParentNode, ParentMethods);
  // ---------------------------------------------------------------- Element
  class Attr {
    constructor(owner, name) { def(this, '_owner', owner); def(this, '_name', name); def(this, '_value', ''); }
    get name() { return this._name; }
    get localName() { return this._name; }
    get nodeName() { return this._name; }
    get nodeType() { return 2; }
    get specified() { return true; }
    get ownerElement() { return this._owner; }
    get namespaceURI() { return null; }
    get prefix() { return null; }
    get value() { return this._owner ? N.getAttr(this._owner[ID], this._name) || '' : this._value; }
    set value(v) { if (this._owner) this._owner.setAttribute(this._name, v); else this._value = String(v); }
    get nodeValue() { return this.value; }
    set nodeValue(v) { this.value = v; }
    get textContent() { return this.value; }
    set textContent(v) { this.value = v; }
  }
  const attrNode = (el, name) => {
    if (!el._attrs) def(el, '_attrs', new Map());
    let a = el._attrs.get(name);
    if (!a) { a = new Attr(el, name); el._attrs.set(name, a); }
    return a;
  };
  class NamedNodeMap {
    item(i) { const v = this[i >>> 0]; return v === undefined ? null : v; }
    getNamedItem(n) { return this._el.getAttributeNode(n); }
    getNamedItemNS(ns, n) { return this._el.getAttributeNode(n); }
    setNamedItem(a) { return this._el.setAttributeNode(a); }
    removeNamedItem(n) { const a = this._el.getAttributeNode(n); if (!a) fail('NotFoundError'); return this._el.removeAttributeNode(a); }
    *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this[i]; }
  }
  const goodNames = new Map();
  const NAME_RE = /^[A-Za-z_:\u0080-\uffff][\w.:\u0080-\uffff-]*$/;
  const camel = (s) => s.replace(/-([a-z])/g, (m, c) => c.toUpperCase());
  const kebab = (s) => (s === 'cssFloat' ? 'float' : s.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase()));
  function parseStyle(text) {
    const out = [];
    for (const part of String(text || '').split(';')) {
      const i = part.indexOf(':');
      if (i < 0) continue;
      const k = lower(part.slice(0, i).trim());
      let v = part.slice(i + 1).trim(), pri = '';
      if (/!\s*important$/i.test(v)) { v = v.replace(/\s*!\s*important$/i, ''); pri = 'important'; }
      if (!k || !v) continue;
      const at = out.findIndex((d) => d[0] === k);
      if (at >= 0) out.splice(at, 1);
      out.push([k, v, pri]);
    }
    return out;
  }
  const styleOf = (el) => declarations(() => N.getAttr(el[ID], 'style') || '', (text) => { N.setAttr(el[ID], 'style', text); ver++; });
  // A CSSStyleDeclaration over a block of declarations kept as text.
  function declarations(getText, setText) {
    const read = () => parseStyle(getText());
    const write = (d) => setText(d.map((p) => p[0] + ': ' + p[1] + (p[2] ? ' !important' : '')).join('; ') + (d.length ? ';' : ''));
    const api = {
      getPropertyValue(k) { const p = read().find((d) => d[0] === lower(k)); return p ? p[1] : ''; },
      getPropertyPriority(k) { const p = read().find((d) => d[0] === lower(k)); return p ? p[2] : ''; },
      setProperty(k, v, pri) {
        k = lower(k);
        const d = read().filter((p) => p[0] !== k);
        if (v !== null && v !== undefined && String(v) !== '') d.push([k, String(v), pri ? 'important' : '']);
        write(d);
      },
      removeProperty(k) { k = lower(k); const d = read(); const p = d.find((x) => x[0] === k); write(d.filter((x) => x[0] !== k)); return p ? p[1] : ''; },
      item(i) { const d = read(); return i < d.length ? d[i][0] : ''; },
    };
    return new Proxy(api, {
      get(t, k) {
        if (typeof k !== 'string') return undefined;
        if (k in t) return t[k];
        if (k === 'cssText') return getText();
        if (k === 'length') return read().length;
        const i = index(k);
        if (i >= 0) return t.item(i);
        return t.getPropertyValue(kebab(k));
      },
      set(t, k, v) {
        if (k === 'cssText') setText(String(v)); else t.setProperty(kebab(k), v);
        return true;
      },
      has(t, k) { return typeof k === 'string'; },
    });
  }
  class DOMTokenList {
    constructor(el, attr) { def(this, '_el', el); def(this, '_attr', attr); }
    _get() { return (N.getAttr(this._el[ID], this._attr) || '').split(/\s+/).filter(Boolean); }
    _set(l) { N.setAttr(this._el[ID], this._attr, l.join(' ')); ver++; }
    get length() { return this._get().length; }
    get value() { return N.getAttr(this._el[ID], this._attr) || ''; }
    set value(v) { N.setAttr(this._el[ID], this._attr, String(v)); ver++; }
    item(i) { const l = this._get(); return i < l.length ? l[i] : null; }
    contains(t) { return this._get().includes(String(t)); }
    add(...ts) { const l = this._get(); for (const t of ts) if (!l.includes(String(t))) l.push(String(t)); this._set(l); }
    remove(...ts) { this._set(this._get().filter((t) => !ts.map(String).includes(t))); }
    toggle(t, force) {
      const has = this.contains(t);
      const want = force === undefined ? !has : !!force;
      if (want && !has) this.add(t); else if (!want && has) this.remove(t);
      return want;
    }
    replace(a, b) { const l = this._get(); const i = l.indexOf(String(a)); if (i < 0) return false; l[i] = String(b); this._set(l); return true; }
    forEach(f, self) { this._get().forEach((t, i) => f.call(self, t, i, this)); }
    toString() { return this.value; }
    [Symbol.iterator]() { return this._get()[Symbol.iterator](); }
  }
  class Element extends Node {
    get namespaceURI() { return this._ns === undefined ? HTML_NS : this._ns; }
    get localName() { const n = N.name(this[ID]); const i = n.indexOf(':'); return this._ns !== undefined && i >= 0 ? n.slice(i + 1) : n; }
    get prefix() { const n = N.name(this[ID]); const i = n.indexOf(':'); return this._ns !== undefined && i >= 0 ? n.slice(0, i) : null; }
    get tagName() { const n = N.name(this[ID]); return this._ns === undefined ? n.toUpperCase() : n; }
    get id() { return N.getAttr(this[ID], 'id') || ''; }
    set id(v) { this.setAttribute('id', v); }
    get className() { return N.getAttr(this[ID], 'class') || ''; }
    set className(v) { this.setAttribute('class', v); }
    get classList() { if (!this._classList) def(this, '_classList', new DOMTokenList(this, 'class')); return this._classList; }
    set classList(v) { this.setAttribute('class', v); }
    get attributes() {
      if (!this._attributes) {
        const proto = Object.create(NamedNodeMap.prototype);
        def(proto, '_el', this);
        def(this, '_attributes', live(() => N.attrNames(this[ID]).map((n) => attrNode(this, n)), proto, (l, k) => l.find((a) => a.name === k)));
      }
      return this._attributes;
    }
    _an(name) { return this._ns === undefined ? lower(name) : String(name); }
    getAttribute(name) { return N.getAttr(this[ID], this._an(name)); }
    getAttributeNS(ns, name) { return N.getAttr(this[ID], String(name)); }
    setAttribute(name, value) {
      name = String(name);
      if (!NAME_RE.test(name)) fail('InvalidCharacterError');
      N.setAttr(this[ID], this._an(name), String(value)); ver++;
      attrChanged(this, this._an(name));
    }
    setAttributeNS(ns, name, value) { N.setAttr(this[ID], String(name), String(value)); ver++; }
    hasAttribute(name) { return N.getAttr(this[ID], this._an(name)) !== null; }
    hasAttributeNS(ns, name) { return N.getAttr(this[ID], String(name)) !== null; }
    hasAttributes() { return N.attrNames(this[ID]).length > 0; }
    removeAttribute(name) { N.removeAttr(this[ID], this._an(name)); ver++; }
    removeAttributeNS(ns, name) { N.removeAttr(this[ID], String(name)); ver++; }
    getAttributeNames() { return N.attrNames(this[ID]); }
    toggleAttribute(name, force) {
      const has = this.hasAttribute(name);
      const want = force === undefined ? !has : !!force;
      if (want && !has) this.setAttribute(name, ''); else if (!want && has) this.removeAttribute(name);
      return want;
    }
    getAttributeNode(name) { name = this._an(name); return N.getAttr(this[ID], name) === null ? null : attrNode(this, name); }
    getAttributeNodeNS(ns, name) { return this.getAttributeNode(name); }
    setAttributeNode(a) {
      if (!(a instanceof Attr)) throw new TypeError('not an Attr');
      if (a._owner && a._owner !== this) fail('InUseAttributeError');
      const old = this.getAttributeNode(a._name);
      if (!a._owner) {
        const v = a._value;
        a._owner = this;
        if (!this._attrs) def(this, '_attrs', new Map());
        if (old && old !== a) { old._value = old.value; old._owner = null; }
        this._attrs.set(a._name, a);
        N.setAttr(this[ID], a._name, v); ver++;
      }
      return old === a ? a : old;
    }
    setAttributeNodeNS(a) { return this.setAttributeNode(a); }
    removeAttributeNode(a) {
      if (!(a instanceof Attr) || a._owner !== this) fail('NotFoundError');
      a._value = a.value; a._owner = null;
      this._attrs.delete(a._name);
      N.removeAttr(this[ID], a._name); ver++;
      return a;
    }
    get innerHTML() { return N.serialize(this[ID], false); }
    set innerHTML(html) {
      const frag = wrap(N.parse(html === null ? '' : String(html), this.localName, N.ns(this[ID])));
      for (const c of N.children(this[ID])) remove(wrap(c));
      insert(this, frag, null);
    }
    get outerHTML() { return N.serialize(this[ID], true); }
    set outerHTML(html) { const p = this.parentNode; if (p) { const frag = wrap(N.parse(String(html), p.nodeType === 1 ? p.localName : 'body', p.nodeType === 1 ? N.ns(p[ID]) : null)); const next = this.nextSibling; remove(this); insert(p, frag, next); } }
    insertAdjacentElement(where, el) {
      switch (lower(where)) {
        case 'beforebegin': if (this.parentNode) insert(this.parentNode, el, this); break;
        case 'afterbegin': insert(this, el, this.firstChild); break;
        case 'beforeend': insert(this, el, null); break;
        case 'afterend': if (this.parentNode) insert(this.parentNode, el, this.nextSibling); break;
        default: fail('SyntaxError');
      }
      return el;
    }
    insertAdjacentHTML(where, html) {
      const outside = /^(beforebegin|afterend)$/i.test(where);
      const ctx = outside ? this.parentNode : this;
      const el = ctx && ctx.nodeType === 1 ? ctx : null;
      this.insertAdjacentElement(where, wrap(N.parse(String(html), el ? el.localName : 'body', el ? N.ns(el[ID]) : null)));
    }
    insertAdjacentText(where, text) { this.insertAdjacentElement(where, document.createTextNode(String(text))); }
    matches(sel) { const r = N.matches(this[ID], String(sel)); if (r === null) fail('SyntaxError', 'invalid selector: ' + sel); return r; }
    closest(sel) { for (let e = this; e; e = e.parentElement) if (e.matches(sel)) return e; return null; }
    get style() { if (!this._style) def(this, '_style', styleOf(this)); return this._style; }
    set style(v) { this.setAttribute('style', v); }
    get dataset() {
      const el = this;
      return new Proxy({}, {
        get(t, k) { if (typeof k !== 'string') return undefined; const v = N.getAttr(el[ID], 'data-' + kebab(k)); return v === null ? undefined : v; },
        set(t, k, v) { el.setAttribute('data-' + kebab(k), v); return true; },
        has(t, k) { return typeof k === 'string' && N.getAttr(el[ID], 'data-' + kebab(k)) !== null; },
        deleteProperty(t, k) { el.removeAttribute('data-' + kebab(k)); return true; },
        ownKeys() { return N.attrNames(el[ID]).filter((n) => n.startsWith('data-')).map((n) => camel(n.slice(5))); },
        getOwnPropertyDescriptor(t, k) { const v = N.getAttr(el[ID], 'data-' + kebab(k)); return v === null ? undefined : { value: v, writable: true, enumerable: true, configurable: true }; },
      });
    }
    click() {
      // Checkboxes and radio buttons change state before the event and revert if it is cancelled.
      const input = this.localName === 'input' ? this.type : '';
      const was = input === 'checkbox' || input === 'radio' ? this.checked : null;
      if (input === 'checkbox') this.checked = !was; else if (input === 'radio') this.checked = true;
      const go = dispatch(this, new MouseEvent('click', { bubbles: true, cancelable: true, view: g }));
      if (!go) { if (was !== null) this.checked = was; return; }
      const submits = (input === 'submit' || input === 'image') || (this.localName === 'button' && this.type === 'submit');
      const form = submits ? up(this, 'form') : null;
      if (form) dispatch(form, new Event('submit', { bubbles: true, cancelable: true }));
      else if (input === 'reset' && up(this, 'form')) up(this, 'form').reset();
    }
    focus() { document._active = this; }
    blur() { if (document._active === this) document._active = null; }
    scrollIntoView() {}
  }
  mixin(Element, Object.assign({}, ParentNode, SiblingGetters), Object.assign({}, ParentMethods, ChildMethods));
  Element.prototype.webkitMatchesSelector = Element.prototype.matches;
  // Attribute reflection: s = string, u = URL, b = boolean, i = integer.
  function reflect(cls, props) {
    for (const prop in props) {
      const kind = props[prop][0], attr = props[prop].slice(2) || lower(prop);
      const d = { configurable: true, enumerable: true };
      if (kind === 'b') {
        d.get = function () { return N.getAttr(this[ID], attr) !== null; };
        d.set = function (v) { if (v) N.setAttr(this[ID], attr, ''); else N.removeAttr(this[ID], attr); ver++; };
      } else if (kind === 'i') {
        d.get = function () { const v = parseInt(N.getAttr(this[ID], attr), 10); return isNaN(v) ? 0 : v; };
        d.set = function (v) { N.setAttr(this[ID], attr, String(v | 0)); ver++; };
      } else if (kind === 'u') {
        d.get = function () { const v = N.getAttr(this[ID], attr); return v === null ? '' : N.resolve(v); };
        d.set = function (v) { N.setAttr(this[ID], attr, String(v)); ver++; attrChanged(this, attr); };
      } else {
        d.get = function () { return N.getAttr(this[ID], attr) || ''; };
        d.set = function (v) { N.setAttr(this[ID], attr, String(v)); ver++; };
      }
      Object.defineProperty(cls.prototype, prop, d);
    }
  }
  class HTMLElement extends Element {
    get hidden() { return this.hasAttribute('hidden'); }
    set hidden(v) { this.toggleAttribute('hidden', !!v); }
    get innerText() { return this.textContent; }
    set innerText(v) { this.textContent = v; }
    get tabIndex() { const v = parseInt(this.getAttribute('tabindex'), 10); return isNaN(v) ? (/^(a|button|input|select|textarea)$/.test(this.localName) ? 0 : -1) : v; }
    set tabIndex(v) { this.setAttribute('tabindex', v | 0); }
  }
  reflect(HTMLElement, { title: 's', lang: 's', dir: 's', accessKey: 's' });
  const TAGS = {
    a: ['Anchor', { href: 'u', target: 's', rel: 's', name: 's', type: 's', hreflang: 's', download: 's', ping: 's', referrerPolicy: 's' }],
    area: ['Area', { href: 'u', alt: 's', coords: 's', shape: 's', target: 's' }],
    audio: ['Audio', { src: 'u' }], base: ['Base', { href: 'u', target: 's' }],
    body: ['Body', { text: 's', link: 's', vLink: 's', aLink: 's', bgColor: 's', background: 's' }],
    br: ['BR', { clear: 's' }],
    button: ['Button', { name: 's', value: 's', disabled: 'b', autofocus: 'b', formAction: 'u', formEnctype: 's', formMethod: 's', formNoValidate: 'b', formTarget: 's' }],
    data: ['Data', { value: 's' }], datalist: ['DataList', {}], details: ['Details', { open: 'b', name: 's' }], dialog: ['Dialog', { open: 'b' }],
    menu: ['Menu', { compact: 'b' }], meter: ['Meter', {}], output: ['Output', { name: 's', htmlFor: 's:for' }], progress: ['Progress', {}],
    time: ['Time', { dateTime: 's' }],
    canvas: ['Canvas', { width: 'i', height: 'i' }],
    caption: ['TableCaption', { align: 's' }], col: ['TableCol', { span: 'i' }], colgroup: ['TableCol', { span: 'i' }],
    dd: [''], dt: [''], div: ['Div', { align: 's' }], dl: ['DList', {}], embed: ['Embed', { src: 'u', type: 's' }],
    fieldset: ['FieldSet', { name: 's', disabled: 'b' }], font: ['Font', { color: 's', face: 's', size: 's' }],
    form: ['Form', { action: 'u', method: 's', name: 's', target: 's', enctype: 's', acceptCharset: 's:accept-charset', noValidate: 'b' }],
    h1: ['Heading', { align: 's' }], h2: ['Heading', {}], h3: ['Heading', {}], h4: ['Heading', {}], h5: ['Heading', {}], h6: ['Heading', {}],
    head: ['Head', {}], hr: ['HR', { align: 's', size: 's', width: 's', noShade: 'b' }], html: ['Html', { version: 's' }],
    iframe: ['IFrame', { src: 'u', name: 's', width: 's', height: 's', frameBorder: 's', scrolling: 's' }],
    img: ['Image', { src: 'u', alt: 's', name: 's', width: 'i', height: 'i', useMap: 's', isMap: 'b', border: 's', align: 's', hspace: 'i', vspace: 'i', longDesc: 'u' }],
    input: ['Input', { name: 's', disabled: 'b', readOnly: 'b', required: 'b', multiple: 'b', placeholder: 's', src: 'u', alt: 's', accept: 's', maxLength: 'i', size: 'i', min: 's', max: 's', step: 's', pattern: 's', autofocus: 'b', defaultValue: 's:value', defaultChecked: 'b:checked',
      autocomplete: 's', dirName: 's', minLength: 'i', formAction: 'u', formEnctype: 's', formMethod: 's', formNoValidate: 'b', formTarget: 's' }],
    label: ['Label', { htmlFor: 's:for' }], legend: ['Legend', { align: 's' }], li: ['LI', { value: 'i', type: 's' }],
    link: ['Link', { href: 'u', rel: 's', media: 's', type: 's', hreflang: 's', charset: 's', rev: 's', target: 's', disabled: 'b' }],
    map: ['Map', { name: 's' }], meta: ['Meta', { name: 's', content: 's', httpEquiv: 's:http-equiv', scheme: 's' }],
    object: ['Object', { data: 'u', type: 's', name: 's', width: 's', height: 's', useMap: 's' }],
    ol: ['OList', { start: 'i', type: 's', reversed: 'b', compact: 'b' }], optgroup: ['OptGroup', { label: 's', disabled: 'b' }],
    option: ['Option', { disabled: 'b', label: 's', defaultSelected: 'b:selected' }],
    p: ['Paragraph', { align: 's' }], param: ['Param', { name: 's', value: 's' }], pre: ['Pre', { width: 'i' }],
    q: ['Quote', { cite: 'u' }], blockquote: ['Quote', { cite: 'u' }],
    script: ['Script', { src: 'u', type: 's', charset: 's', defer: 'b', async: 'b', event: 's', htmlFor: 's:for' }],
    select: ['Select', { name: 's', disabled: 'b', multiple: 'b', size: 'i', required: 'b' }],
    source: ['Source', { src: 'u', type: 's', media: 's' }], span: ['Span', {}], style: ['Style', { media: 's', type: 's' }],
    table: ['Table', { border: 's', cellPadding: 's', cellSpacing: 's', width: 's', summary: 's', align: 's', bgColor: 's', frame: 's', rules: 's' }],
    tbody: ['TableSection', { align: 's', vAlign: 's' }], thead: ['TableSection', {}], tfoot: ['TableSection', {}],
    td: ['TableCell', { colSpan: 'i', rowSpan: 'i', headers: 's', abbr: 's', align: 's', vAlign: 's', width: 's', height: 's', noWrap: 'b', bgColor: 's', scope: 's', axis: 's' }],
    th: ['TableCell', {}], textarea: ['TextArea', { name: 's', disabled: 'b', readOnly: 'b', required: 'b', placeholder: 's', rows: 'i', cols: 'i', maxLength: 'i', minLength: 'i', wrap: 's', autocomplete: 's', dirName: 's', autofocus: 'b' }],
    title: ['Title', {}], tr: ['TableRow', { align: 's', vAlign: 's', bgColor: 's' }], ul: ['UList', { type: 's', compact: 'b' }],
    video: ['Video', { src: 'u', poster: 'u', width: 'i', height: 'i' }],
  };
  const PLAIN = 'abbr address article aside b bdi bdo cite code dfn em figcaption figure footer header hgroup i kbd main mark nav noscript rp rt ruby s samp section small strong sub summary sup u var wbr acronym big center tt strike nobr';
  const ifaces = {};
  const protoFor = {};
  class HTMLUnknownElement extends HTMLElement {}
  for (const tag in TAGS) {
    const name = TAGS[tag][0];
    if (name === '') { protoFor[tag] = HTMLElement.prototype; continue; }
    const full = 'HTML' + name + 'Element';
    if (!ifaces[full]) {
      ifaces[full] = class extends HTMLElement {};
      Object.defineProperty(ifaces[full], 'name', { value: full });
      g[full] = ifaces[full];
    }
    if (TAGS[tag][1]) reflect(ifaces[full], TAGS[tag][1]);
    protoFor[tag] = ifaces[full].prototype;
  }
  for (const tag of PLAIN.split(' ')) protoFor[tag] = HTMLElement.prototype;
  const own = (cls, getters, methods) => mixin(ifaces[cls], getters, methods);
  const within = (el, sel) => nodes(N.query(el[ID], sel, false) || []);
  const up = (el, tag) => { for (let p = el.parentElement; p; p = p.parentElement) if (p.localName === tag) return p; return null; };
  // Forms.
  const valueProp = {
    get() { return N.value(this[ID]); },
    set(v) { N.setValue(this[ID], v === null ? '' : String(v)); ver++; }, configurable: true, enumerable: true,
  };
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'value', valueProp);
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'checked', {
    get() { const c = N.checked(this[ID]); return c === null ? this.hasAttribute('checked') : c; },
    set(v) {
      N.setChecked(this[ID], !!v); ver++;
      if (v && lower(this.type) === 'radio' && this.name) {
        let root = up(this, 'form');
        if (!root) { root = this; while (root.parentNode) root = root.parentNode; }
        for (const o of within(root, 'input')) if (o !== this && lower(o.type) === 'radio' && o.name === this.name) N.setChecked(o[ID], false);
      }
    }, configurable: true, enumerable: true,
  });
  // A control belongs to the form its `form` attribute names, else to the form it is inside.
  const formGetter = { form() {
    const id = this.localName === 'label' ? null : N.getAttr(this[ID], 'form');
    if (id === null) return up(this, 'form');
    const f = document.getElementById(id);
    return f && f.localName === 'form' ? f : null;
  } };
  for (const c of ['HTMLInputElement', 'HTMLButtonElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'HTMLOptionElement', 'HTMLLabelElement', 'HTMLFieldSetElement', 'HTMLLegendElement', 'HTMLObjectElement', 'HTMLOutputElement']) own(c, formGetter);
  Object.defineProperty(ifaces.HTMLTextAreaElement.prototype, 'value', {
    get() { return N.value(this[ID]); }, set: valueProp.set, configurable: true, enumerable: true,
  });
  own('HTMLTextAreaElement', { defaultValue() { return this.textContent; }, type() { return 'textarea'; } });
  own('HTMLOptionElement', {
    text() { return this.textContent.replace(/\s+/g, ' ').trim(); },
    index() { const s = up(this, 'select'); return s ? Array.prototype.indexOf.call(s.options, this) : 0; },
  });
  Object.defineProperty(ifaces.HTMLOptionElement.prototype, 'value', {
    get() { const v = N.getAttr(this[ID], 'value'); return v === null ? this.text : v; }, set(v) { this.setAttribute('value', v); }, configurable: true, enumerable: true,
  });
  Object.defineProperty(ifaces.HTMLOptionElement.prototype, 'selected', {
    get() {
      if (this._selected !== undefined) return this._selected;
      if (this.hasAttribute('selected')) return true;
      const s = up(this, 'select');
      if (!s || s.multiple) return false;
      const opts = within(s, 'option');
      return !opts.some((o) => o._selected || o.hasAttribute('selected')) && opts[0] === this;
    },
    set(v) {
      const s = up(this, 'select');
      if (v && s && !s.multiple) for (const o of within(s, 'option')) def(o, '_selected', false);
      def(this, '_selected', !!v);
    }, configurable: true, enumerable: true,
  });
  own('HTMLSelectElement', {
    options() { if (!this._options) def(this, '_options', live(() => within(this, 'option'), HTMLCollection.prototype, byName)); return this._options; },
    length() { return within(this, 'option').length; },
    type() { return this.multiple ? 'select-multiple' : 'select-one'; },
  }, {
    add(o, before) { insert(this, o, typeof before === 'number' ? this.options[before] || null : before || null); },
    item(i) { return this.options[i] || null; },
  });
  Object.defineProperty(ifaces.HTMLSelectElement.prototype, 'selectedIndex', {
    get() { return within(this, 'option').findIndex((o) => o.selected); },
    set(i) { within(this, 'option').forEach((o, at) => { def(o, '_selected', at === i); }); }, configurable: true, enumerable: true,
  });
  Object.defineProperty(ifaces.HTMLSelectElement.prototype, 'value', {
    get() { const o = within(this, 'option').find((o) => o.selected); return o ? o.value : ''; },
    set(v) { within(this, 'option').forEach((o) => { def(o, '_selected', o.value === String(v)); }); }, configurable: true, enumerable: true,
  });
  own('HTMLFormElement', {
    elements() { if (!this._elements) def(this, '_elements', live(() => within(this, 'input,button,select,textarea,fieldset,object'), HTMLCollection.prototype, byName)); return this._elements; },
    length() { return this.elements.length; },
  }, {
    submit() {}, reset() { for (const e of this.elements) N.resetValue(e[ID]); for (const o of within(this, 'option')) delete o._selected; ver++; },
  });
  own('HTMLLabelElement', { control() { const f = this.htmlFor; return f ? document.getElementById(f) : this.querySelector('input,button,select,textarea'); } });
  own('HTMLAnchorElement', {
    protocol() { return urlParts(this.href).protocol; }, host() { return urlParts(this.href).host; }, hostname() { return urlParts(this.href).hostname; },
    port() { return urlParts(this.href).port; }, pathname() { return urlParts(this.href).pathname; }, search() { return urlParts(this.href).search; },
    hash() { return urlParts(this.href).hash; }, origin() { return urlParts(this.href).origin; },
  }, { toString() { return this.href; } });
  Object.defineProperty(ifaces.HTMLAnchorElement.prototype, 'text', { get() { return this.textContent; }, set(v) { this.textContent = v; }, configurable: true });
  Object.defineProperty(ifaces.HTMLScriptElement.prototype, 'text', { get() { return this.textContent; }, set(v) { this.textContent = v; }, configurable: true });
  Object.defineProperty(ifaces.HTMLTitleElement.prototype, 'text', { get() { return this.textContent; }, set(v) { this.textContent = v; }, configurable: true });
  for (const c of ['HTMLIFrameElement', 'HTMLObjectElement']) {
    own(c, { contentDocument() { return frameDocument(this); }, contentWindow() { const d = frameDocument(this); return d ? d._view : null; } },
      { getSVGDocument() { return frameDocument(this); } });
  }
  const INPUT_TYPES = 'hidden text search tel url email password date month week time datetime-local number range color checkbox radio file submit image reset button'.split(' ');
  const typeProp = (known, missing) => ({
    get() { const t = lower(N.getAttr(this[ID], 'type') || ''); return known.includes(t) ? t : missing; },
    set(v) { this.setAttribute('type', v); }, configurable: true, enumerable: true,
  });
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'type', typeProp(INPUT_TYPES, 'text'));
  Object.defineProperty(ifaces.HTMLButtonElement.prototype, 'type', typeProp(['submit', 'reset', 'button'], 'submit'));
  // ---------------------------------------------------------------- layout geometry
  class DOMRectReadOnly {
    constructor(x, y, w, h) { def(this, '_r', [+x || 0, +y || 0, +w || 0, +h || 0]); }
    get x() { return this._r[0]; } get y() { return this._r[1]; } get width() { return this._r[2]; } get height() { return this._r[3]; }
    get left() { return Math.min(this._r[0], this._r[0] + this._r[2]); } get top() { return Math.min(this._r[1], this._r[1] + this._r[3]); }
    get right() { return Math.max(this._r[0], this._r[0] + this._r[2]); } get bottom() { return Math.max(this._r[1], this._r[1] + this._r[3]); }
    toJSON() { return { x: this.x, y: this.y, width: this.width, height: this.height, top: this.top, right: this.right, bottom: this.bottom, left: this.left }; }
  }
  class DOMRect extends DOMRectReadOnly {
    set x(v) { this._r[0] = +v; } get x() { return this._r[0]; } set y(v) { this._r[1] = +v; } get y() { return this._r[1]; }
    set width(v) { this._r[2] = +v; } get width() { return this._r[2]; } set height(v) { this._r[3] = +v; } get height() { return this._r[3]; }
  }
  const rectOf = (el) => N.rect(el[ID]);
  const isRootBox = (el) => el === document.documentElement || (el === document.body && N.env('quirks'));
  // The nearest ancestor that offsets are measured from: a positioned one, else the body.
  function offsetParentOf(el) {
    if (el === document.body || el === document.documentElement || !rectOf(el)) return null;
    for (let p = el.parentElement; p; p = p.parentElement) {
      if (p === document.body) return p;
      const pos = N.computed(p[ID], 'position');
      if (pos !== undefined && pos !== 'static') return p;
      if (/^(td|th|table)$/.test(p.localName) && N.computed(el[ID], 'position') === 'static') return p;
    }
    return null;
  }
  // The box offsets are measured from: the offset parent's padding box, or the page when that is an unpositioned body.
  function offsetOrigin(el) {
    const p = offsetParentOf(el);
    if (!p || (p === document.body && N.computed(p[ID], 'position') === 'static')) return null;
    return rectOf(p);
  }
  mixin(Element, {
    offsetParent() { return offsetParentOf(this); },
    offsetWidth() { const r = rectOf(this); return r ? Math.round(r[2] - r[0]) : 0; },
    offsetHeight() { const r = rectOf(this); return r ? Math.round(r[3] - r[1]) : 0; },
    offsetLeft() { const r = rectOf(this); if (!r) return 0; const pr = offsetOrigin(this); return Math.round(r[0] - (pr ? pr[4] : 0)); },
    offsetTop() { const r = rectOf(this); if (!r) return 0; const pr = offsetOrigin(this); return Math.round(r[1] - (pr ? pr[5] : 0)); },
    clientWidth() { if (isRootBox(this)) return g.innerWidth; const r = rectOf(this); return r ? Math.round(r[6] - r[4]) : 0; },
    clientHeight() { if (isRootBox(this)) return g.innerHeight; const r = rectOf(this); return r ? Math.round(r[7] - r[5]) : 0; },
    clientLeft() { const r = rectOf(this); return r ? Math.round(r[4] - r[0]) : 0; },
    clientTop() { const r = rectOf(this); return r ? Math.round(r[5] - r[1]) : 0; },
    scrollWidth() { return this.clientWidth; },
    scrollHeight() {
      if (!isRootBox(this)) return this.clientHeight;
      const r = rectOf(document.documentElement);
      return Math.max(g.innerHeight, r ? Math.round(r[3]) : 0);
    },
  }, {
    getBoundingClientRect() { const r = rectOf(this); return r ? new DOMRect(r[0] - g.scrollX, r[1] - g.scrollY, r[2] - r[0], r[3] - r[1]) : new DOMRect(0, 0, 0, 0); },
    getClientRects() { const r = rectOf(this); return r ? [this.getBoundingClientRect()] : []; },
  });
  for (const k of ['scrollTop', 'scrollLeft']) {
    Object.defineProperty(Element.prototype, k, {
      get() { return isRootBox(this) ? (k === 'scrollTop' ? g.scrollY : g.scrollX) : 0; },
      set(v) { if (isRootBox(this) && k === 'scrollTop') N.scrollTo(+v || 0); }, configurable: true, enumerable: true,
    });
  }
  // ---------------------------------------------------------------- event handler properties
  // on<event> properties: a function set by script, else the element's on<event> attribute compiled on demand.
  const HANDLERS = 'abort blur cancel change click close contextmenu dblclick error focus input invalid keydown keypress keyup load mousedown mouseenter mouseleave mousemove mouseout mouseover mouseup reset resize scroll select submit toggle wheel'.split(' ');
  const handlerProps = {};
  for (const type of HANDLERS) {
    const d = {
      get() {
        const set = this._on && this._on[type];
        if (set !== undefined) return set;
        if (this[ID] === undefined || N.type(this[ID]) !== 1) return null;
        const src = N.getAttr(this[ID], 'on' + type);
        if (src === null) return null;
        if (!this._onSrc || this._onSrc[type] !== src) {
          if (!this._onSrc) { def(this, '_onSrc', {}); def(this, '_onFn', {}); }
          this._onSrc[type] = src;
          try { this._onFn[type] = new Function('event', src); } catch (e) { report(e); this._onFn[type] = null; }
        }
        return this._onFn[type];
      },
      set(f) { if (!this._on) def(this, '_on', {}); this._on[type] = typeof f === 'function' ? f : null; },
      configurable: true, enumerable: true,
    };
    Object.defineProperty(HTMLElement.prototype, 'on' + type, d);
    handlerProps[type] = d;
  }
  // ---------------------------------------------------------------- form controls
  const FLAGS = { valueMissing: 1, typeMismatch: 2, patternMismatch: 4, tooLong: 8, rangeUnderflow: 16, rangeOverflow: 32, stepMismatch: 64, badInput: 128, customError: 256, tooShort: 512 };
  class ValidityState {
    get valid() { return N.validity(this._el[ID]) <= 0; }
  }
  for (const k in FLAGS) Object.defineProperty(ValidityState.prototype, k, { get() { const f = N.validity(this._el[ID]); return f > 0 && (f & FLAGS[k]) !== 0; }, configurable: true, enumerable: true });
  const MESSAGES = [[1, 'Please fill in this field.'], [2, 'Please enter a value of the right kind.'], [4, 'Please match the requested format.'], [16, 'The value is too low.'], [32, 'The value is too high.'], [64, 'Please enter a value on an allowed step.']];
  const validation = [{
    validity() { if (!this._validity) { const v = new ValidityState(); def(v, '_el', this); def(this, '_validity', v); } return this._validity; },
    willValidate() { return N.validity(this[ID]) >= 0; },
    validationMessage() {
      const f = N.validity(this[ID]);
      if (f <= 0) return '';
      if (f & 256) return N.custom(this[ID]);
      const m = MESSAGES.find((m) => f & m[0]);
      return m ? m[1] : 'The value is not valid.';
    },
  }, {
    setCustomValidity(msg) { N.setCustom(this[ID], String(msg)); ver++; },
    checkValidity() { if (N.validity(this[ID]) <= 0) return true; dispatch(this, new Event('invalid', { cancelable: true })); return false; },
    reportValidity() { return this.checkValidity(); },
  }];
  for (const c of ['HTMLInputElement', 'HTMLButtonElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'HTMLFieldSetElement', 'HTMLOutputElement', 'HTMLObjectElement']) own(c, validation[0], validation[1]);
  const formControls = (root) => within(root, 'input,button,select,textarea,fieldset,object,output');
  const checkAll = (root) => { let ok = true; for (const e of formControls(root)) if (!e.checkValidity()) ok = false; return ok; };
  own('HTMLFormElement', {}, { checkValidity() { return checkAll(this); }, reportValidity() { return checkAll(this); } });
  own('HTMLFieldSetElement', {
    type() { return 'fieldset'; },
    elements() { if (!this._elements) def(this, '_elements', live(() => formControls(this), HTMLCollection.prototype, byName)); return this._elements; },
  });
  // Labels: the label elements whose control is this one.
  const labelable = { labels() { if (!this._labels) def(this, '_labels', live(() => { const me = this; return nodes(N.query(0, 'label', false) || []).filter((l) => l.control === me); }, NodeList.prototype)); return this._labels; } };
  for (const c of ['HTMLInputElement', 'HTMLButtonElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'HTMLOutputElement', 'HTMLProgressElement', 'HTMLMeterElement']) own(c, labelable);
  // Dates and times as numbers: milliseconds since 1970, or months for type=month.
  const DAY = 86400000;
  const pad = (n, w) => String(n).padStart(w, '0');
  function mondayOfWeek(year, week) {
    const jan4 = Date.UTC(2000, 0, 4) + (new Date(Date.UTC(2000, 0, 4)).setUTCFullYear(year) - Date.UTC(2000, 0, 4));
    return jan4 - ((new Date(jan4).getUTCDay() + 6) % 7) * DAY + (week - 1) * 7 * DAY;
  }
  function utc(y, mo, d, h, mi, s, ms) { const t = new Date(Date.UTC(2000, mo, d, h || 0, mi || 0, s || 0, ms || 0)); t.setUTCFullYear(y); return t.getTime(); }
  function timeToMs(t) { const m = /^(\d\d):(\d\d)(?::(\d\d)(?:\.(\d{1,3}))?)?$/.exec(t); return m ? ((+m[1] * 60 + +m[2]) * 60 + +(m[3] || 0)) * 1000 + +((m[4] || '0').padEnd(3, '0')) : NaN; }
  function msToTime(ms) {
    const s = Math.floor(ms / 1000), frac = ms % 1000;
    let out = pad(Math.floor(s / 3600) % 24, 2) + ':' + pad(Math.floor(s / 60) % 60, 2);
    if (s % 60 || frac) out += ':' + pad(s % 60, 2);
    if (frac) out += '.' + pad(frac, 3);
    return out;
  }
  const msToDate = (ms) => { const d = new Date(ms); return pad(d.getUTCFullYear(), 4) + '-' + pad(d.getUTCMonth() + 1, 2) + '-' + pad(d.getUTCDate(), 2); };
  function toNumber(type, v) {
    if (v === '') return NaN;
    let m;
    switch (type) {
      case 'number': case 'range': return parseFloat(v);
      case 'date': m = /^(\d+)-(\d\d)-(\d\d)$/.exec(v); return m ? utc(+m[1], m[2] - 1, +m[3]) : NaN;
      case 'month': m = /^(\d+)-(\d\d)$/.exec(v); return m ? (m[1] - 1970) * 12 + (m[2] - 1) : NaN;
      case 'week': m = /^(\d+)-W(\d\d)$/.exec(v); return m ? mondayOfWeek(+m[1], +m[2]) : NaN;
      case 'time': return timeToMs(v);
      case 'datetime-local': m = /^(\d+)-(\d\d)-(\d\d)T(.+)$/.exec(v); return m ? utc(+m[1], m[2] - 1, +m[3]) + timeToMs(m[4]) : NaN;
      default: return NaN;
    }
  }
  function fromNumber(type, n) {
    if (!isFinite(n)) return '';
    switch (type) {
      case 'number': case 'range': return String(n);
      case 'date': return msToDate(n);
      case 'month': return pad(1970 + Math.floor(n / 12), 4) + '-' + pad(((n % 12) + 12) % 12 + 1, 2);
      case 'week': {
        // The week's year is the year of its Thursday.
        const thursday = new Date(n - ((new Date(n).getUTCDay() + 6) % 7) * DAY + 3 * DAY), year = thursday.getUTCFullYear();
        return pad(year, 4) + '-W' + pad(Math.round((thursday.getTime() - mondayOfWeek(year, 1) - 3 * DAY) / (7 * DAY)) + 1, 2);
      }
      case 'time': return msToTime(((n % DAY) + DAY) % DAY);
      case 'datetime-local': return msToDate(n) + 'T' + msToTime(((n % DAY) + DAY) % DAY);
      default: return '';
    }
  }
  // Default step and the factor from step units to the type's number: [default, scale].
  const STEPS = { number: [1, 1], range: [1, 1], date: [1, DAY], month: [1, 1], week: [1, 7 * DAY], time: [60, 1000], 'datetime-local': [60, 1000] };
  const TEXT_TYPES = /^(text|search|tel|url|password|email)$/;
  function step(el, n, sign) {
    const type = el.type, rule = STEPS[type];
    const attr = N.getAttr(el[ID], 'step');
    if (!rule || (attr !== null && lower(attr) === 'any')) fail('InvalidStateError');
    const parsed = parseFloat(attr);
    const size = (parsed > 0 ? parsed : rule[0]) * rule[1];
    const min = toNumber(type, N.getAttr(el[ID], 'min') || ''), max = toNumber(type, N.getAttr(el[ID], 'max') || '');
    if (min > max) return;
    let v = toNumber(type, el.value);
    if (isNaN(v)) v = 0;
    // Weeks are counted from a Monday: the one that starts the week of 1 January 1970.
    const base = isNaN(min) ? (type === 'week' ? -259200000 : 0) : min;
    // A value off the step grid first moves onto it, in the direction asked for.
    const off = (v - base) / size, onGrid = Math.abs(off - Math.round(off)) < 1e-9;
    n = n === undefined ? 1 : Math.trunc(n);
    if (!onGrid) { v = base + (sign > 0 ? Math.ceil(off) : Math.floor(off)) * size; n -= 1; }
    v += sign * n * size;
    if (!isNaN(min) && v < min) v = min;
    if (!isNaN(max) && v > max) v = base + Math.floor((max - base) / size) * size;
    el.value = fromNumber(type, +v.toPrecision(15));
  }
  class FileList { constructor() { this.length = 0; } item() { return null; } *[Symbol.iterator]() {} }
  own('HTMLInputElement', {
    list() { const id = N.getAttr(this[ID], 'list'); const el = id === null ? null : document.getElementById(id); return el && el.localName === 'datalist' ? el : null; },
    files() { if (this.type !== 'file') return null; if (!this._files) def(this, '_files', new FileList()); return this._files; },
  }, {
    stepUp(n) { step(this, n, 1); },
    stepDown(n) { step(this, n, -1); },
    select() { if (TEXT_TYPES.test(this.type)) def(this, '_sel', [0, this.value.length, 'none']); },
    setSelectionRange(start, end, dir) {
      if (!TEXT_TYPES.test(this.type)) fail('InvalidStateError');
      const len = this.value.length;
      end = Math.min(end >>> 0, len); start = Math.min(start >>> 0, end);
      def(this, '_sel', [start, end, dir === 'forward' || dir === 'backward' ? dir : 'none']);
    },
  });
  const selection = (i) => ({
    get() { if (this.localName === 'input' && !TEXT_TYPES.test(this.type)) return null; const len = this.value.length; return this._sel ? (i === 2 ? this._sel[2] : Math.min(this._sel[i], len)) : (i === 2 ? 'none' : len); },
    set(v) {
      if (this.localName === 'input' && !TEXT_TYPES.test(this.type)) fail('InvalidStateError');
      const len = this.value.length, s = this._sel ? this._sel.slice() : [len, len, 'none'];
      s[i] = i === 2 ? (v === 'forward' || v === 'backward' ? v : 'none') : Math.min(v >>> 0, len);
      if (s[0] > s[1]) s[i === 0 ? 1 : 0] = s[i];
      def(this, '_sel', s);
    }, configurable: true, enumerable: true,
  });
  for (const c of ['HTMLInputElement', 'HTMLTextAreaElement']) {
    ['selectionStart', 'selectionEnd', 'selectionDirection'].forEach((k, i) => Object.defineProperty(ifaces[c].prototype, k, selection(i)));
  }
  def(ifaces.HTMLTextAreaElement.prototype, 'select', ifaces.HTMLInputElement.prototype.select);
  def(ifaces.HTMLTextAreaElement.prototype, 'setSelectionRange', function (start, end, dir) {
    const len = this.value.length; end = Math.min(end >>> 0, len); start = Math.min(start >>> 0, end);
    def(this, '_sel', [start, end, dir === 'forward' || dir === 'backward' ? dir : 'none']);
  });
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'valueAsNumber', {
    get() { return toNumber(this.type, this.value); },
    set(n) { if (!STEPS[this.type]) fail('InvalidStateError'); this.value = fromNumber(this.type, +n); }, configurable: true, enumerable: true,
  });
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'valueAsDate', {
    get() {
      const type = this.type;
      if (!/^(date|month|week|time)$/.test(type)) return null;
      const n = toNumber(type, this.value);
      if (isNaN(n)) return null;
      return new Date(type === 'month' ? utc(1970 + Math.floor(n / 12), ((n % 12) + 12) % 12, 1) : n);
    },
    set(d) {
      const type = this.type;
      if (!/^(date|month|week|time)$/.test(type)) fail('InvalidStateError');
      if (d === null) { this.value = ''; return; }
      if (!(d instanceof Date)) throw new TypeError('not a Date');
      this.value = fromNumber(type, type === 'month' ? (d.getUTCFullYear() - 1970) * 12 + d.getUTCMonth() : d.getTime());
    }, configurable: true, enumerable: true,
  });
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'indeterminate', {
    get() { return !!this._indeterminate; }, set(v) { def(this, '_indeterminate', !!v); }, configurable: true, enumerable: true,
  });
  // An image button's width and height are its rendered size.
  for (const dim of ['width', 'height']) {
    Object.defineProperty(ifaces.HTMLInputElement.prototype, dim, {
      get() { return this.type === 'image' ? (dim === 'width' ? this.offsetWidth : this.offsetHeight) : 0; },
      set(v) { N.setAttr(this[ID], dim, String(v | 0)); ver++; }, configurable: true, enumerable: true,
    });
  }
  own('HTMLDataListElement', { options() { if (!this._options) def(this, '_options', live(() => within(this, 'option'), HTMLCollection.prototype)); return this._options; } });
  own('HTMLOutputElement', { type() { return 'output'; } });
  Object.defineProperty(ifaces.HTMLOutputElement.prototype, 'value', { get() { return this.textContent; }, set(v) { if (this._default === undefined) def(this, '_default', this.textContent); this.textContent = v; }, configurable: true, enumerable: true });
  Object.defineProperty(ifaces.HTMLOutputElement.prototype, 'defaultValue', { get() { return this._default !== undefined ? this._default : this.textContent; }, set(v) { if (this._default === undefined) this.textContent = v; else def(this, '_default', String(v)); }, configurable: true, enumerable: true });
  // Numeric attributes with a default and limits: progress and meter.
  const num = (el, name, missing) => { const v = parseFloat(N.getAttr(el[ID], name)); return isFinite(v) ? v : missing; };
  const numberProp = (cls, name, get) => Object.defineProperty(ifaces[cls].prototype, name, { get, set(v) { if (!isFinite(v)) throw new TypeError('not a finite number'); this.setAttribute(name, +v); }, configurable: true, enumerable: true });
  const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), Math.max(lo, hi));
  numberProp('HTMLProgressElement', 'max', function () { const v = num(this, 'max', 1); return v > 0 ? v : 1; });
  numberProp('HTMLProgressElement', 'value', function () { return clamp(num(this, 'value', 0), 0, this.max); });
  own('HTMLProgressElement', { position() { return this.hasAttribute('value') ? this.value / this.max : -1; } });
  numberProp('HTMLMeterElement', 'min', function () { return num(this, 'min', 0); });
  numberProp('HTMLMeterElement', 'max', function () { return Math.max(num(this, 'max', 1), this.min); });
  numberProp('HTMLMeterElement', 'value', function () { return clamp(num(this, 'value', 0), this.min, this.max); });
  numberProp('HTMLMeterElement', 'low', function () { return clamp(num(this, 'low', this.min), this.min, this.max); });
  numberProp('HTMLMeterElement', 'high', function () { return clamp(num(this, 'high', this.max), this.low, this.max); });
  numberProp('HTMLMeterElement', 'optimum', function () { return clamp(num(this, 'optimum', (this.min + this.max) / 2), this.min, this.max); });
  // Dialogs and disclosure widgets.
  own('HTMLDialogElement', {}, {
    show() { this.setAttribute('open', ''); },
    showModal() { if (this.hasAttribute('open')) fail('InvalidStateError'); this.setAttribute('open', ''); },
    close(value) {
      if (!this.hasAttribute('open')) return;
      this.removeAttribute('open');
      if (value !== undefined) this.returnValue = String(value);
      addTimer(() => dispatch(this, new Event('close')), 0, [], false);
    },
  });
  ifaces.HTMLDialogElement.prototype.returnValue = '';
  own('HTMLImageElement', { complete() { return true; }, naturalWidth() { return 0; }, naturalHeight() { return 0; } });
  // width and height give the rendered size: from the style if it sets one, else from the attribute.
  for (const dim of ['width', 'height']) {
    Object.defineProperty(ifaces.HTMLImageElement.prototype, dim, {
      get() {
        const css = N.computed(this[ID], dim);
        if (css !== undefined && /px$/.test(css)) return Math.round(parseFloat(css));
        const v = parseInt(N.getAttr(this[ID], dim), 10);
        return isNaN(v) ? 0 : v;
      },
      set(v) { N.setAttr(this[ID], dim, String(v | 0)); ver++; }, configurable: true, enumerable: true,
    });
  }
  // Tables.
  const kidsOf = (el, tags) => N.children(el[ID]).filter((c) => N.type(c) === 1 && tags.includes(N.name(c))).map(wrap);
  const tableRows = (t) => {
    const out = [];
    for (const h of kidsOf(t, ['thead'])) out.push(...kidsOf(h, ['tr']));
    for (const c of kidsOf(t, ['tbody', 'tr'])) { if (c.localName === 'tr') out.push(c); else out.push(...kidsOf(c, ['tr'])); }
    for (const f of kidsOf(t, ['tfoot'])) out.push(...kidsOf(f, ['tr']));
    return out;
  };
  function insertAt(parent, list, i, make) {
    if (i === undefined) i = -1;
    if (i < -1 || i > list.length) fail('IndexSizeError');
    const el = make();
    insert(parent, el, i === -1 || i === list.length ? null : list[i]);
    return el;
  }
  function deleteAt(list, i) {
    if (i === -1) i = list.length - 1;
    if (i < 0 || i >= list.length) { if (list.length === 0 && i === -1) return; fail('IndexSizeError'); }
    remove(list[i]);
  }
  const section = (tag) => ({
    get() { return kidsOf(this, [tag])[0] || null; },
    set(v) { const old = kidsOf(this, [tag])[0]; if (old) remove(old); if (v) { if (tag === 'thead') insert(this, v, kidsOf(this, ['tbody', 'tfoot', 'tr'])[0] || null); else insert(this, v, null); } },
    configurable: true, enumerable: true,
  });
  Object.defineProperty(ifaces.HTMLTableElement.prototype, 'tHead', section('thead'));
  Object.defineProperty(ifaces.HTMLTableElement.prototype, 'tFoot', section('tfoot'));
  Object.defineProperty(ifaces.HTMLTableElement.prototype, 'caption', {
    get() { return kidsOf(this, ['caption'])[0] || null; },
    set(v) { const old = kidsOf(this, ['caption'])[0]; if (old) remove(old); if (v) insert(this, v, this.firstChild); }, configurable: true, enumerable: true,
  });
  own('HTMLTableElement', {
    rows() { if (!this._rows) def(this, '_rows', live(() => tableRows(this), HTMLCollection.prototype, byName)); return this._rows; },
    tBodies() { if (!this._tBodies) def(this, '_tBodies', live(() => kidsOf(this, ['tbody']), HTMLCollection.prototype, byName)); return this._tBodies; },
  }, {
    createCaption() { return this.caption || (this.caption = document.createElement('caption'), this.caption); },
    deleteCaption() { const c = this.caption; if (c) remove(c); },
    createTHead() { return this.tHead || (this.tHead = document.createElement('thead'), this.tHead); },
    deleteTHead() { const c = this.tHead; if (c) remove(c); },
    createTFoot() { return this.tFoot || (this.tFoot = document.createElement('tfoot'), this.tFoot); },
    deleteTFoot() { const c = this.tFoot; if (c) remove(c); },
    createTBody() { const b = document.createElement('tbody'); const last = kidsOf(this, ['tbody']).pop(); insert(this, b, last ? last.nextSibling : null); return b; },
    insertRow(i) {
      const rows = tableRows(this);
      if (i === undefined) i = -1;
      if (i < -1 || i > rows.length) fail('IndexSizeError');
      const tr = document.createElement('tr');
      if (rows.length === 0) {
        const body = kidsOf(this, ['tbody']).pop() || this.appendChild(document.createElement('tbody'));
        body.appendChild(tr);
      } else if (i === -1 || i === rows.length) rows[rows.length - 1].parentNode.appendChild(tr);
      else rows[i].parentNode.insertBefore(tr, rows[i]);
      return tr;
    },
    deleteRow(i) { deleteAt(tableRows(this), i); },
  });
  own('HTMLTableSectionElement', {
    rows() { if (!this._rows) def(this, '_rows', live(() => kidsOf(this, ['tr']), HTMLCollection.prototype, byName)); return this._rows; },
  }, {
    insertRow(i) { return insertAt(this, kidsOf(this, ['tr']), i, () => document.createElement('tr')); },
    deleteRow(i) { deleteAt(kidsOf(this, ['tr']), i); },
  });
  own('HTMLTableRowElement', {
    cells() { if (!this._cells) def(this, '_cells', live(() => kidsOf(this, ['td', 'th']), HTMLCollection.prototype, byName)); return this._cells; },
    rowIndex() { const t = up(this, 'table'); return t ? tableRows(t).indexOf(this) : -1; },
    sectionRowIndex() { const p = this.parentNode; return p ? kidsOf(p, ['tr']).indexOf(this) : -1; },
  }, {
    insertCell(i) { return insertAt(this, kidsOf(this, ['td', 'th']), i, () => document.createElement('td')); },
    deleteCell(i) { deleteAt(kidsOf(this, ['td', 'th']), i); },
  });
  own('HTMLTableCellElement', { cellIndex() { const p = this.parentNode; return p ? kidsOf(p, ['td', 'th']).indexOf(this) : -1; } });
  // ---------------------------------------------------------------- style sheets (CSSOM)
  // Split stylesheet text into its top-level rules, comments removed.
  function splitRules(text) {
    const out = [];
    let depth = 0, cur = '', quote = '';
    const push = () => { cur = cur.trim(); if (cur) out.push(cur); cur = ''; };
    for (let i = 0; i < text.length; i++) {
      const c = text[i];
      if (quote) {
        cur += c;
        if (c === '\\' && i + 1 < text.length) cur += text[++i]; else if (c === quote) quote = '';
        continue;
      }
      if (c === '/' && text[i + 1] === '*') { const e = text.indexOf('*/', i + 2); i = e < 0 ? text.length : e + 1; cur += ' '; continue; }
      cur += c;
      if (c === '"' || c === "'") quote = c;
      else if (c === '{') depth++;
      else if (c === '}') { if (depth > 0) depth--; if (depth === 0) { if (cur.includes('{')) push(); else cur = ''; } }
      else if (c === ';' && depth === 0) { if (cur[0] === '@' || cur.trim()[0] === '@') push(); else cur = ''; }
    }
    if (depth > 0) { cur += '}'.repeat(depth); push(); }
    return out;
  }
  class CSSRule {
    constructor(sheet, text) { def(this, 'parentStyleSheet', sheet); def(this, '_text', text); }
    get type() {
      const t = this._text;
      return t[0] !== '@' ? 1 : /^@charset/i.test(t) ? 2 : /^@import/i.test(t) ? 3 : /^@media/i.test(t) ? 4 : /^@font-face/i.test(t) ? 5 : /^@page/i.test(t) ? 6 : 0;
    }
    get cssText() { return this._text; }
    get parentRule() { return null; }
    get selectorText() { return this.type === 1 ? this._text.slice(0, this._text.indexOf('{')).trim() : undefined; }
    set selectorText(v) { if (this.type === 1) this._set(String(v) + ' ' + this._text.slice(this._text.indexOf('{'))); }
    get conditionText() { return this.type === 4 ? this._text.slice(6, this._text.indexOf('{')).trim() : undefined; }
    get media() { const rule = this; return this.type === 4 ? { get mediaText() { return rule.conditionText; }, get length() { return rule.conditionText.split(',').length; } } : undefined; }
    get cssRules() {
      if (this.type !== 4) return undefined;
      const body = this._text.slice(this._text.indexOf('{') + 1, this._text.lastIndexOf('}'));
      const l = Object.create(CSSRuleList.prototype);
      const rules = splitRules(body).map((t) => new CSSRule(this.parentStyleSheet, t));
      rules.forEach((r, i) => { l[i] = r; });
      def(l, 'length', rules.length);
      return l;
    }
    get style() {
      const t = this.type;
      if (t !== 1 && t !== 5 && t !== 6) return undefined;
      if (!this._style) {
        def(this, '_style', declarations(
          () => this._text.slice(this._text.indexOf('{') + 1, this._text.lastIndexOf('}')).trim(),
          (body) => this._set(this._text.slice(0, this._text.indexOf('{')).trim() + ' { ' + body + ' }')));
      }
      return this._style;
    }
    _set(text) { this._text = text; this.parentStyleSheet._commit(); }
  }
  Object.assign(CSSRule, { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6 });
  Object.assign(CSSRule.prototype, { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6 });
  class CSSRuleList { item(i) { const v = this[i >>> 0]; return v === undefined ? null : v; } }
  class StyleSheetList { item(i) { const v = this[i >>> 0]; return v === undefined ? null : v; } }
  class StyleSheet {}
  // The sheet of a <style> or <link rel=stylesheet> element. Its rules follow the element's text
  // until insertRule or deleteRule changes them; the style engine then uses the changed rules.
  class CSSStyleSheet extends StyleSheet {
    constructor(owner) { super(); def(this, 'ownerNode', owner); }
    get type() { return 'text/css'; }
    get href() { return this.ownerNode.localName === 'link' ? this.ownerNode.href : null; }
    get title() { return this.ownerNode.getAttribute('title'); }
    get media() { const o = this.ownerNode; return { get mediaText() { return o.getAttribute('media') || ''; }, get length() { return (o.getAttribute('media') || '').split(',').filter((m) => m.trim()).length; } }; }
    get disabled() { return false; }
    get parentStyleSheet() { return null; }
    get ownerRule() { return null; }
    _source() {
      const o = this.ownerNode;
      if (o.localName !== 'link') return o.textContent;
      const href = o.getAttribute('href') || '';
      if (this._from !== href) {
        const r = href ? N.fetch(href) : null;
        def(this, '_from', href); def(this, '_linked', r && !/^text\/html/i.test(r[1]) ? r[2] : '');
      }
      return this._linked;
    }
    _list() {
      const key = this._source();
      if (this._key !== key || !this._rules) { def(this, '_key', key); def(this, '_rules', splitRules(key).map((t) => new CSSRule(this, t))); }
      return this._rules;
    }
    _commit() { N.setSheet(this.ownerNode[ID], this._list().map((r) => r._text).join('\n')); ver++; }
    get cssRules() { if (!this._live) def(this, '_live', live(() => this._list().slice(), CSSRuleList.prototype)); return this._live; }
    get rules() { return this.cssRules; }
    insertRule(text, index) {
      const list = this._list();
      index = index === undefined ? 0 : index >>> 0;
      if (index > list.length) fail('IndexSizeError');
      const parts = splitRules(String(text));
      if (parts.length !== 1) fail('SyntaxError');
      list.splice(index, 0, new CSSRule(this, parts[0]));
      this._commit();
      return index;
    }
    deleteRule(index) {
      const list = this._list();
      index >>>= 0;
      if (index >= list.length) fail('IndexSizeError');
      list.splice(index, 1);
      this._commit();
    }
    addRule(selector, style, index) { this.insertRule(selector + ' { ' + style + ' }', index === undefined ? this._list().length : index); return -1; }
    removeRule(index) { this.deleteRule(index === undefined ? 0 : index); }
  }
  const sheetOf = (el) => { if (!el._sheet) def(el, '_sheet', new CSSStyleSheet(el)); return el._sheet; };
  own('HTMLStyleElement', { sheet() { return sheetOf(this); } });
  own('HTMLLinkElement', { sheet() { return /(^|\s)stylesheet(\s|$)/i.test(this.getAttribute('rel') || '') ? sheetOf(this) : null; } });
  // ---------------------------------------------------------------- SVG
  // The SVG interfaces cover the document structure and attribute values; nothing is drawn yet.
  const SVG_UNITS = ['', '', '%', 'em', 'ex', 'px', 'cm', 'mm', 'in', 'pt', 'pc'];
  const SVG_PX = { '': 1, px: 1, em: 16, ex: 8, cm: 96 / 2.54, mm: 96 / 25.4, in: 96, pt: 96 / 72, pc: 16 };
  class SVGLength {
    constructor(el, attr) { def(this, '_el', el); def(this, '_attr', attr); }
    _parts() {
      const m = /^\s*([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)\s*(%|em|ex|px|cm|mm|in|pt|pc)?\s*$/i.exec(N.getAttr(this._el[ID], this._attr) || '0');
      return m ? [parseFloat(m[1]), lower(m[2] || '')] : [0, ''];
    }
    get unitType() { const u = this._parts()[1]; return u === '' ? 1 : SVG_UNITS.indexOf(u); }
    get valueInSpecifiedUnits() { return this._parts()[0]; }
    set valueInSpecifiedUnits(v) { this._el.setAttribute(this._attr, String(+v) + this._parts()[1]); }
    get valueAsString() { const p = this._parts(); return p[0] + p[1]; }
    set valueAsString(v) { this._el.setAttribute(this._attr, String(v)); }
    get value() { const p = this._parts(); if (p[1] === '%') fail('NotSupportedError'); return p[0] * SVG_PX[p[1]]; }
    set value(v) { const u = this._parts()[1]; if (u === '%') fail('NotSupportedError'); this._el.setAttribute(this._attr, String(+v / SVG_PX[u]) + u); }
    newValueSpecifiedUnits(type, v) { if (!(type >= 1 && type <= 10)) fail('NotSupportedError'); this._el.setAttribute(this._attr, String(+v) + SVG_UNITS[type]); }
    convertToSpecifiedUnits(type) { if (!(type >= 1 && type <= 10) || type === 2) fail('NotSupportedError'); const u = SVG_UNITS[type]; this._el.setAttribute(this._attr, String(this.value / SVG_PX[u]) + u); }
  }
  const SVG_LENGTH_TYPES = { SVG_LENGTHTYPE_UNKNOWN: 0, SVG_LENGTHTYPE_NUMBER: 1, SVG_LENGTHTYPE_PERCENTAGE: 2, SVG_LENGTHTYPE_EMS: 3, SVG_LENGTHTYPE_EXS: 4,
    SVG_LENGTHTYPE_PX: 5, SVG_LENGTHTYPE_CM: 6, SVG_LENGTHTYPE_MM: 7, SVG_LENGTHTYPE_IN: 8, SVG_LENGTHTYPE_PT: 9, SVG_LENGTHTYPE_PC: 10 };
  Object.assign(SVGLength, SVG_LENGTH_TYPES);
  Object.assign(SVGLength.prototype, SVG_LENGTH_TYPES);
  // No animation runs, so the animated value is always the base value.
  class SVGAnimatedLength { constructor(el, attr) { const v = new SVGLength(el, attr); def(this, 'baseVal', v); def(this, 'animVal', v); } }
  class SVGElement extends Element {
    get style() { if (!this._style) def(this, '_style', styleOf(this)); return this._style; }
    get ownerSVGElement() { for (let p = this.parentNode; p; p = p.parentNode) if (p instanceof SVGSVGElement) return p; return null; }
    get viewportElement() { return this.ownerSVGElement; }
  }
  class SVGGraphicsElement extends SVGElement {}
  class SVGSVGElement extends SVGGraphicsElement {
    getElementById(id) { const r = N.query(this[ID], '[id="' + String(id).replace(/["\\]/g, '\\$&') + '"]', true); return r && r.length ? wrap(r[0]) : null; }
  }
  class SVGGeometryElement extends SVGGraphicsElement {}
  class SVGTextContentElement extends SVGGraphicsElement {
    getNumberOfChars() { return this.textContent.length; }
  }
  class SVGTextPositioningElement extends SVGTextContentElement {}
  const svgProto = {}, svgClasses = { SVGElement, SVGGraphicsElement, SVGSVGElement, SVGGeometryElement, SVGTextContentElement, SVGTextPositioningElement, SVGLength, SVGAnimatedLength };
  const SVG_TAGS = {
    svg: ['SVG', SVGSVGElement, 'x y width height'], g: ['G', SVGGraphicsElement, ''], defs: ['Defs', SVGGraphicsElement, ''],
    rect: ['Rect', SVGGeometryElement, 'x y width height rx ry'], circle: ['Circle', SVGGeometryElement, 'cx cy r'],
    ellipse: ['Ellipse', SVGGeometryElement, 'cx cy rx ry'], line: ['Line', SVGGeometryElement, 'x1 y1 x2 y2'],
    path: ['Path', SVGGeometryElement, ''], polygon: ['Polygon', SVGGeometryElement, ''], polyline: ['Polyline', SVGGeometryElement, ''],
    image: ['Image', SVGGraphicsElement, 'x y width height'], use: ['Use', SVGGraphicsElement, 'x y width height'],
    text: ['Text', SVGTextPositioningElement, ''], tspan: ['TSpan', SVGTextPositioningElement, ''], textPath: ['TextPath', SVGTextContentElement, ''],
    title: ['Title', SVGElement, ''], desc: ['Desc', SVGElement, ''], style: ['Style', SVGElement, ''], a: ['A', SVGGraphicsElement, ''],
  };
  for (const tag in SVG_TAGS) {
    const [name, base, lengths] = SVG_TAGS[tag];
    const full = 'SVG' + name + 'Element';
    const cls = tag === 'svg' ? SVGSVGElement : class extends base {};
    Object.defineProperty(cls, 'name', { value: full });
    for (const attr of lengths.split(' ').filter(Boolean)) {
      Object.defineProperty(cls.prototype, attr, { get() { const k = '_len_' + attr; if (!this[k]) def(this, k, new SVGAnimatedLength(this, attr)); return this[k]; }, configurable: true, enumerable: true });
    }
    svgProto[tag] = cls.prototype;
    svgClasses[full] = cls;
  }
  // ---------------------------------------------------------------- wrappers
  function wrap(id) {
    if (id === null || id === undefined || id < 0) return null;
    let w = cache.get(id);
    if (w) return w;
    let proto, ns = null;
    switch (N.type(id)) {
      case 1: {
        const name = N.name(id);
        ns = N.ns(id);
        if (ns === null) proto = protoFor[name] || (name.includes('-') ? HTMLElement.prototype : HTMLUnknownElement.prototype);
        else if (ns === SVG_NS) proto = svgProto[name.slice(name.indexOf(':') + 1)] || SVGElement.prototype;
        else proto = Element.prototype;
        break;
      }
      case 3: proto = Text.prototype; break;
      case 8: proto = Comment.prototype; break;
      case 9: proto = Document.prototype; break;
      case 10: proto = DocumentType.prototype; break;
      default: proto = DocumentFragment.prototype;
    }
    w = Object.create(proto);
    def(w, ID, id);
    if (ns !== null) def(w, '_ns', ns === '' ? null : ns);
    cache.set(id, w);
    return w;
  }
  // ---------------------------------------------------------------- traversal
  const NodeFilter = { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xFFFFFFFF, SHOW_ELEMENT: 1, SHOW_ATTRIBUTE: 2, SHOW_TEXT: 4,
    SHOW_CDATA_SECTION: 8, SHOW_ENTITY_REFERENCE: 16, SHOW_ENTITY: 32, SHOW_PROCESSING_INSTRUCTION: 64, SHOW_COMMENT: 128, SHOW_DOCUMENT: 256,
    SHOW_DOCUMENT_TYPE: 512, SHOW_DOCUMENT_FRAGMENT: 1024, SHOW_NOTATION: 2048 };
  function accept(t, node) {
    if (!((t.whatToShow >>> 0) & (1 << (node.nodeType - 1)))) return 3;
    const f = t.filter;
    if (f === null) return 1;
    if (t._active) fail('InvalidStateError');
    t._active = true;
    try { return (typeof f === 'function' ? f(node) : f.acceptNode(node)) & 0xFFFF; } finally { t._active = false; }
  }
  const following = (node, root) => { // next in document order, staying under root
    if (node.firstChild) return node.firstChild;
    for (let n = node; n && n !== root; n = n.parentNode) if (n.nextSibling) return n.nextSibling;
    return null;
  };
  const preceding = (node, root) => {
    if (node === root) return null;
    let p = node.previousSibling;
    if (!p) return node.parentNode;
    while (p.lastChild) p = p.lastChild;
    return p;
  };
  class NodeIterator {
    constructor(root, show, filter) {
      this.root = root; this.whatToShow = show; this.filter = filter;
      def(this, '_ref', root); def(this, '_before', true); def(this, '_active', false); def(this, '_moved', false);
      iterators.push(this);
    }
    get referenceNode() { return this._ref; }
    get pointerBeforeReferenceNode() { return this._before; }
    get expandEntityReferences() { return false; }
    _step(forward) {
      const start = [this._ref, this._before];
      const restore = () => { this._ref = start[0]; this._before = start[1]; };
      let node = this._ref, before = this._before;
      try {
        for (;;) {
          if (forward) {
            if (!before) { node = following(node, this.root); if (!node) { restore(); return null; } } else before = false;
          } else if (before) { node = preceding(node, this.root); if (!node) { restore(); return null; } } else before = true;
          // The candidate is the reference while the filter runs, so a filter that removes nodes moves the iterator correctly.
          this._ref = node; this._before = before; this._moved = false;
          const candidate = node;
          const r = accept(this, node);
          if (this._moved) { node = this._ref; before = this._before; }
          if (r === 1) return candidate;
        }
      } catch (e) { restore(); throw e; }
    }
    nextNode() { return this._step(true); }
    previousNode() { return this._step(false); }
    detach() {}
    _removing(id) {
      const gone = wrap(id);
      if (gone === this.root || !ancestorOrSelf(gone, this._ref) || !ancestorOrSelf(this.root, gone)) return;
      this._moved = true;
      if (this._before) {
        let next = gone;
        while (next && next !== this.root && !next.nextSibling) next = next.parentNode;
        next = next && next !== this.root ? next.nextSibling : null;
        if (next) { this._ref = next; return; }
        this._before = false;
      }
      let prev = gone.previousSibling;
      if (!prev) { this._ref = gone.parentNode; return; }
      while (prev.lastChild) prev = prev.lastChild;
      this._ref = prev;
    }
  }
  class TreeWalker {
    constructor(root, show, filter) { this.root = root; this.whatToShow = show; this.filter = filter; this.currentNode = root; def(this, '_active', false); }
    get expandEntityReferences() { return false; }
    parentNode() {
      let n = this.currentNode;
      while (n && n !== this.root) { n = n.parentNode; if (n && accept(this, n) === 1) return (this.currentNode = n); }
      return null;
    }
    _child(first) {
      let n = first ? this.currentNode.firstChild : this.currentNode.lastChild;
      while (n) {
        const r = accept(this, n);
        if (r === 1) return (this.currentNode = n);
        if (r === 3) { const c = first ? n.firstChild : n.lastChild; if (c) { n = c; continue; } }
        for (;;) {
          const s = first ? n.nextSibling : n.previousSibling;
          if (s) { n = s; break; }
          const p = n.parentNode;
          if (!p || p === this.root || p === this.currentNode) return null;
          n = p;
        }
      }
      return null;
    }
    firstChild() { return this._child(true); }
    lastChild() { return this._child(false); }
    _sibling(next) {
      let n = this.currentNode;
      if (n === this.root) return null;
      for (;;) {
        let s = next ? n.nextSibling : n.previousSibling;
        while (s) {
          n = s;
          const r = accept(this, n);
          if (r === 1) return (this.currentNode = n);
          s = next ? n.firstChild : n.lastChild;
          if (r === 2 || !s) s = next ? n.nextSibling : n.previousSibling;
        }
        n = n.parentNode;
        if (!n || n === this.root) return null;
        if (accept(this, n) === 1) return null;
      }
    }
    nextSibling() { return this._sibling(true); }
    previousSibling() { return this._sibling(false); }
    previousNode() {
      let n = this.currentNode;
      while (n !== this.root) {
        let s = n.previousSibling;
        while (s) {
          n = s;
          let r = accept(this, n);
          while (r !== 2 && n.lastChild) { n = n.lastChild; r = accept(this, n); }
          if (r === 1) return (this.currentNode = n);
          s = n.previousSibling;
        }
        if (n === this.root || !n.parentNode) return null;
        n = n.parentNode;
        if (accept(this, n) === 1) return (this.currentNode = n);
      }
      return null;
    }
    nextNode() {
      let n = this.currentNode, r = 1;
      for (;;) {
        while (r !== 2 && n.firstChild) {
          n = n.firstChild;
          r = accept(this, n);
          if (r === 1) return (this.currentNode = n);
        }
        let s = null, t = n;
        while (t) {
          if (t === this.root) return null;
          s = t.nextSibling;
          if (s) break;
          t = t.parentNode;
        }
        if (!s) return null;
        n = s;
        r = accept(this, n);
        if (r === 1) return (this.currentNode = n);
      }
    }
  }
  // ---------------------------------------------------------------- Range
  // -1 if point (n1, o1) is before (n2, o2), 0 if equal, 1 if after.
  function cmpPoints(n1, o1, n2, o2) {
    if (n1 === n2) return o1 === o2 ? 0 : o1 < o2 ? -1 : 1;
    const pos = n1.compareDocumentPosition(n2);
    if (pos & 2) return -cmpPoints(n2, o2, n1, o1);
    if (pos & 16) {
      let c = n2;
      while (c.parentNode !== n1) c = c.parentNode;
      if (indexOf(c) < o1) return 1;
    }
    return -1;
  }
  const rootOf = (n) => n.getRootNode();
  const isText = (n) => { const t = typeOf(n); return t === 3 || t === 8; };
  class Range {
    constructor(doc) { def(this, 'sc', doc); def(this, 'so', 0); def(this, 'ec', doc); def(this, 'eo', 0); ranges.push(this); }
    get startContainer() { return this.sc; }
    get startOffset() { return this.so; }
    get endContainer() { return this.ec; }
    get endOffset() { return this.eo; }
    get collapsed() { return this.sc === this.ec && this.so === this.eo; }
    get commonAncestorContainer() { let c = this.sc; while (c && !ancestorOrSelf(c, this.ec)) c = c.parentNode; return c; }
    _set(n, o, start) {
      if (!isNode(n)) throw new TypeError('not a Node');
      if (typeOf(n) === 10) fail('InvalidNodeTypeError');
      if (o > nodeLen(n)) fail('IndexSizeError');
      if (start) {
        if (rootOf(n) !== rootOf(this.ec) || cmpPoints(n, o, this.ec, this.eo) > 0) { this.ec = n; this.eo = o; }
        this.sc = n; this.so = o;
      } else {
        if (rootOf(n) !== rootOf(this.sc) || cmpPoints(n, o, this.sc, this.so) < 0) { this.sc = n; this.so = o; }
        this.ec = n; this.eo = o;
      }
    }
    _rel(n, start, after) { const p = n.parentNode; if (!p) fail('InvalidNodeTypeError'); this._set(p, indexOf(n) + (after ? 1 : 0), start); }
    setStart(n, o) { this._set(n, o >>> 0, true); }
    setEnd(n, o) { this._set(n, o >>> 0, false); }
    setStartBefore(n) { this._rel(n, true, false); }
    setStartAfter(n) { this._rel(n, true, true); }
    setEndBefore(n) { this._rel(n, false, false); }
    setEndAfter(n) { this._rel(n, false, true); }
    collapse(toStart) { if (toStart) { this.ec = this.sc; this.eo = this.so; } else { this.sc = this.ec; this.so = this.eo; } }
    selectNode(n) { const p = n.parentNode; if (!p) fail('InvalidNodeTypeError'); const i = indexOf(n); this.sc = this.ec = p; this.so = i; this.eo = i + 1; }
    selectNodeContents(n) { if (typeOf(n) === 10) fail('InvalidNodeTypeError'); this.sc = this.ec = n; this.so = 0; this.eo = nodeLen(n); }
    compareBoundaryPoints(how, r) {
      if (how > 3 || how < 0) fail('NotSupportedError');
      if (rootOf(this.sc) !== rootOf(r.sc)) fail('WrongDocumentError');
      switch (how) {
        case 0: return cmpPoints(this.sc, this.so, r.sc, r.so);
        case 1: return cmpPoints(this.ec, this.eo, r.sc, r.so);
        case 2: return cmpPoints(this.ec, this.eo, r.ec, r.eo);
        default: return cmpPoints(this.sc, this.so, r.ec, r.eo);
      }
    }
    comparePoint(n, o) {
      if (rootOf(n) !== rootOf(this.sc)) fail('WrongDocumentError');
      if (typeOf(n) === 10) fail('InvalidNodeTypeError');
      if (o > nodeLen(n)) fail('IndexSizeError');
      return cmpPoints(n, o, this.sc, this.so) < 0 ? -1 : cmpPoints(n, o, this.ec, this.eo) > 0 ? 1 : 0;
    }
    isPointInRange(n, o) { return rootOf(n) === rootOf(this.sc) && this.comparePoint(n, o) === 0; }
    intersectsNode(n) {
      if (rootOf(n) !== rootOf(this.sc)) return false;
      const p = n.parentNode;
      if (!p) return true;
      const i = indexOf(n);
      return cmpPoints(p, i, this.ec, this.eo) < 0 && cmpPoints(p, i + 1, this.sc, this.so) > 0;
    }
    // Shared by cloneContents (extract = false) and extractContents (extract = true).
    _contents(extract) {
      const doc = typeOf(this.sc) === 9 ? this.sc : this.sc.ownerDocument;
      const frag = doc.createDocumentFragment();
      if (this.collapsed) return frag;
      const sc = this.sc, so = this.so, ec = this.ec, eo = this.eo;
      const piece = (node, from, to) => {
        const c = node.cloneNode(false);
        N.setData(c[ID], N.data(node[ID]).slice(from, to));
        frag.appendChild(c);
        if (extract) replaceData(node, from, to - from, '');
      };
      if (sc === ec && isText(sc)) { piece(sc, so, eo); return frag; }
      let common = sc;
      while (!ancestorOrSelf(common, ec)) common = common.parentNode;
      const childToward = (n) => { let c = n; while (c.parentNode !== common) c = c.parentNode; return c; };
      const first = ancestorOrSelf(sc, ec) ? null : childToward(sc);
      const last = ancestorOrSelf(ec, sc) ? null : childToward(ec);
      const contained = nodes(N.children(common[ID])).filter((c) => { const i = indexOf(c); return cmpPoints(common, i, sc, so) >= 0 && cmpPoints(common, i + 1, ec, eo) <= 0; });
      if (contained.some((c) => typeOf(c) === 10)) fail('HierarchyRequestError');
      let newNode = sc, newOffset = so;
      if (!ancestorOrSelf(sc, ec)) {
        let ref = sc;
        while (ref.parentNode && !ancestorOrSelf(ref.parentNode, ec)) ref = ref.parentNode;
        newNode = ref.parentNode; newOffset = indexOf(ref) + 1;
      }
      const partial = (node, a, ao, b, bo) => {
        const c = node.cloneNode(false);
        frag.appendChild(c);
        const sub = new Range(doc);
        sub.sc = a; sub.so = ao; sub.ec = b; sub.eo = bo;
        c.appendChild(sub._contents(extract));
        ranges.splice(ranges.indexOf(sub), 1);
      };
      if (first && isText(first)) piece(sc, so, nodeLen(sc)); else if (first) partial(first, sc, so, first, nodeLen(first));
      for (const c of contained) frag.appendChild(extract ? c : c.cloneNode(true));
      if (last && isText(last)) piece(ec, 0, eo); else if (last) partial(last, last, 0, ec, eo);
      if (extract) { this.sc = this.ec = newNode; this.so = this.eo = newOffset; }
      return frag;
    }
    cloneContents() { return this._contents(false); }
    extractContents() { return this._contents(true); }
    deleteContents() { this._contents(true); }
    insertNode(node) {
      const sc = this.sc;
      if (typeOf(sc) === 8 || (typeOf(sc) === 3 && !sc.parentNode) || sc === node) fail('HierarchyRequestError');
      let ref = typeOf(sc) === 3 ? sc : wrap(N.children(sc[ID])[this.so]);
      const parent = ref ? ref.parentNode : sc;
      checkInsert(parent, node, ref);
      if (typeOf(sc) === 3) ref = sc.splitText(this.so);
      if (node === ref) ref = ref.nextSibling;
      if (node.parentNode) remove(node);
      let off = ref ? indexOf(ref) : nodeLen(parent);
      off += typeOf(node) === 11 ? nodeLen(node) : 1;
      insert(parent, node, ref);
      if (this.collapsed) { this.ec = parent; this.eo = off; }
    }
    surroundContents(parent) {
      const a = typeOf(this.sc) === 3 ? this.sc.parentNode : this.sc, b = typeOf(this.ec) === 3 ? this.ec.parentNode : this.ec;
      if (a !== b) fail('InvalidStateError');
      const t = typeOf(parent);
      if (t === 9 || t === 10 || t === 11) fail('InvalidNodeTypeError');
      const frag = this.extractContents();
      for (const c of N.children(parent[ID])) remove(wrap(c));
      this.insertNode(parent);
      parent.appendChild(frag);
      this.selectNode(parent);
    }
    cloneRange() { const r = new Range(this.sc); r.sc = this.sc; r.so = this.so; r.ec = this.ec; r.eo = this.eo; return r; }
    detach() {}
    toString() {
      let out = '';
      const walk = (id) => {
        if (N.type(id) === 3) {
          const t = wrap(id), d = N.data(id);
          if (t === this.sc || t === this.ec) out += d.slice(t === this.sc ? this.so : 0, t === this.ec ? this.eo : d.length);
          else if (cmpPoints(t, 0, this.sc, this.so) >= 0 && cmpPoints(t, d.length, this.ec, this.eo) <= 0) out += d;
        } else for (const c of N.children(id)) walk(c);
      };
      walk(this.commonAncestorContainer[ID]);
      return out;
    }
  }
  Object.assign(Range, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
  Object.assign(Range.prototype, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
  // ---------------------------------------------------------------- Document
  // getComputedStyle: values come from the style engine and are always current.
  function computedStyle(el) {
    const value = (k) => { if (!isNode(el) || typeOf(el) !== 1) return ''; const v = N.computed(el[ID], lower(k)); return v === undefined ? '' : v; };
    return new Proxy({ getPropertyValue: value, getPropertyPriority() { return ''; }, item() { return ''; }, length: 0, cssText: '' }, {
      get(t, k) { return typeof k !== 'string' ? undefined : k in t ? t[k] : value(kebab(k)); },
      set() { fail('NoModificationAllowedError'); },
      has(t, k) { return typeof k === 'string'; },
    });
  }
  // The document held by an <iframe> or <object>, loaded on first use.
  function frameDocument(el) {
    if (el._cdoc === undefined) {
      const attr = el.localName === 'object' ? 'data' : 'src';
      const src = el.getAttribute(attr);
      if (el.localName === 'object' && src === null) { def(el, '_cdoc', null); return null; }
      const loaded = N.loadDoc(src || '', el[ID]);
      const doc = wrap(loaded[0]);
      if (loaded[1] === 'xml') def(doc, '_xml', true);
      const view = { document: doc, parent: g, top: g, frameElement: el, getComputedStyle: computedStyle, location: urlParts(src ? N.resolve(src) : 'about:blank'), name: el.getAttribute('name') || '' };
      view.window = view.self = view;
      def(doc, '_view', view);
      def(el, '_cdoc', doc);
      runFrameScripts(doc);
    }
    return el._cdoc;
  }
  function urlParts(href) {
    const m = /^([a-z][a-z0-9+.-]*:)(?:\/\/([^\/?#:]*)(?::(\d+))?)?([^?#]*)(\?[^#]*)?(#.*)?$/i.exec(href) || [];
    const hostname = m[2] || '', port = m[3] || '';
    const host = hostname + (port ? ':' + port : '');
    return { href, protocol: m[1] || '', hostname, port, host, pathname: m[4] || '', search: m[5] || '', hash: m[6] || '',
      origin: /^(https?|ftp):$/.test(m[1] || '') ? m[1] + '//' + host : 'null' };
  }
  class DOMImplementation {
    hasFeature() { return true; }
    createDocumentType(name, publicId, systemId) {
      name = String(name);
      if (!NAME_RE.test(name)) fail('InvalidCharacterError');
      if (/^:|:$|:.*:/.test(name)) fail('NamespaceError');
      const d = wrap(N.create(10, name));
      def(d, '_public', String(publicId || '')); def(d, '_system', String(systemId || ''));
      return d;
    }
    createDocument(ns, qname, doctype) {
      const doc = wrap(N.create(9, ''));
      def(doc, '_xml', true);
      if (doctype) doc.appendChild(doctype);
      if (qname !== null && qname !== undefined && qname !== '') doc.appendChild(doc.createElementNS(ns, qname));
      return doc;
    }
    createHTMLDocument(title) {
      const doc = wrap(N.loadDoc('', null)[0]);
      doc.insertBefore(wrap(N.create(10, 'html')), doc.firstChild);
      if (title !== undefined) doc.title = title;
      return doc;
    }
  }
  let currentScript = null, writeFor = null, writeRef = null;
  class Document extends Node {
    get documentElement() { const c = N.children(this[ID]).find((c) => N.type(c) === 1); return c === undefined ? null : wrap(c); }
    get doctype() { const c = N.children(this[ID]).find((c) => N.type(c) === 10); return c === undefined ? null : wrap(c); }
    get head() { const r = N.query(this[ID], 'html > head', true); return r && r.length ? wrap(r[0]) : null; }
    get body() { const r = N.query(this[ID], 'html > body, html > frameset', true); return r && r.length ? wrap(r[0]) : null; }
    set body(v) { const old = this.body; if (old) old.parentNode.replaceChild(v, old); else this.documentElement.appendChild(v); }
    get title() { const r = N.query(this[ID], 'title', true); return r && r.length ? N.text(r[0]).replace(/\s+/g, ' ').trim() : ''; }
    set title(v) {
      let t = this.querySelector('title');
      if (!t) { t = this.createElement('title'); (this.head || this.documentElement).appendChild(t); }
      t.textContent = v;
    }
    get implementation() { if (!this._impl) def(this, '_impl', new DOMImplementation()); return this._impl; }
    get defaultView() { return this === document ? g : this._view || null; }
    get location() { return g.location; }
    set location(v) { g.location.href = v; }
    get URL() { return N.env('url'); }
    get documentURI() { return N.env('url'); }
    get compatMode() { return N.env('quirks') ? 'BackCompat' : 'CSS1Compat'; }
    get characterSet() { return 'UTF-8'; }
    get charset() { return 'UTF-8'; }
    get inputEncoding() { return 'UTF-8'; }
    get contentType() { return 'text/html'; }
    get referrer() { return ''; }
    get domain() { return urlParts(N.env('url')).hostname; }
    get cookie() { return ''; }
    set cookie(v) {}
    get currentScript() { return currentScript; }
    get activeElement() { return this._active || this.body; }
    get hidden() { return false; }
    get visibilityState() { return 'visible'; }
    get forms() { return this._col('form'); }
    get images() { return this._col('img'); }
    get links() { return this._col('a[href], area[href]'); }
    get scripts() { return this._col('script'); }
    get anchors() { return this._col('a[name]'); }
    get embeds() { return this._col('embed'); }
    get styleSheets() {
      if (!this._sheets) def(this, '_sheets', live(() => nodes(N.query(this[ID], 'style, link[rel~=stylesheet]', false) || []).filter((e) => N.ns(e[ID]) === null).map(sheetOf), StyleSheetList.prototype));
      return this._sheets;
    }
    get all() { return this._col('*'); }
    _col(sel) {
      if (!this._cols) def(this, '_cols', {});
      if (!this._cols[sel]) this._cols[sel] = live(() => nodes(N.query(this[ID], sel, false) || []), HTMLCollection.prototype, byName);
      return this._cols[sel];
    }
    createElement(name) {
      name = String(name);
      // Names seen before skip validation, and a new HTML element's wrapper needs no lookups.
      let tag = this._xml ? undefined : goodNames.get(name);
      if (tag === undefined) {
        if (!NAME_RE.test(name)) fail('InvalidCharacterError');
        tag = this._xml ? name : lower(name);
        if (!this._xml && goodNames.size < 2000) goodNames.set(name, tag);
      }
      const id = N.create(1, tag);
      const w = Object.create(protoFor[tag] || (tag.includes('-') ? HTMLElement.prototype : HTMLUnknownElement.prototype));
      def(w, ID, id);
      cache.set(id, w);
      return this === document ? w : this._own(w);
    }
    _own(n) { if (this !== document) def(n, '_doc', this); return n; }
    createRange() { return new Range(this); }
    createElementNS(ns, qname) {
      qname = String(qname);
      if (!NAME_RE.test(qname) || /^:|:$|:.*:/.test(qname)) fail(NAME_RE.test(qname) ? 'NamespaceError' : 'InvalidCharacterError');
      if (qname.includes(':') && (ns === null || ns === '')) fail('NamespaceError');
      if (qname.startsWith('xml:') && ns !== 'http://www.w3.org/XML/1998/namespace') fail('NamespaceError');
      if ((qname === 'xmlns' || qname.startsWith('xmlns:')) !== (ns === 'http://www.w3.org/2000/xmlns/')) fail('NamespaceError');
      if (ns === HTML_NS) return this._own(wrap(N.create(1, qname)));
      return this._own(wrap(N.create(1, qname, ns === null || ns === undefined ? '' : String(ns))));
    }
    createTextNode(data) { return this._own(wrap(N.create(3, String(data)))); }
    createComment(data) { return this._own(wrap(N.create(8, String(data)))); }
    createDocumentFragment() { return this._own(wrap(N.create(11, ''))); }
    createAttribute(name) { name = String(name); if (!NAME_RE.test(name)) fail('InvalidCharacterError'); return new Attr(null, lower(name)); }
    createAttributeNS(ns, name) { return new Attr(null, String(name)); }
    createEvent(kind) {
      const k = lower(kind);
      const map = { event: Event, events: Event, htmlevents: Event, customevent: CustomEvent, uievent: UIEvent, uievents: UIEvent,
        mouseevent: MouseEvent, mouseevents: MouseEvent, keyboardevent: KeyboardEvent, keyevents: KeyboardEvent };
      if (!map[k]) fail('NotSupportedError');
      const e = new map[k]('');
      e._init = false;
      return e;
    }
    createNodeIterator(root, show, filter) {
      if (!isNode(root)) throw new TypeError('root is not a Node');
      return new NodeIterator(root, show === undefined ? 0xFFFFFFFF : show, filter || null);
    }
    createTreeWalker(root, show, filter) {
      if (!isNode(root)) throw new TypeError('root is not a Node');
      return new TreeWalker(root, show === undefined ? 0xFFFFFFFF : show, filter || null);
    }
    getElementById(id) { const r = N.query(this[ID], '[id="' + String(id).replace(/["\\]/g, '\\$&') + '"]', true); return r && r.length ? wrap(r[0]) : null; }
    getElementsByName(name) { name = String(name); return live(() => nodes(N.query(this[ID], '*', false)).filter((e) => e.getAttribute('name') === name), NodeList.prototype); }
    importNode(n, deep) { return n.cloneNode(deep); }
    adoptNode(n) { if (typeOf(n) === 9) fail('NotSupportedError'); remove(n); return n; }
    hasFocus() { return true; }
    write(...parts) {
      // A document that is open, or one in a frame that has finished loading, is replaced by what is written.
      if (this._buf !== undefined || this !== document) {
        if (this._buf === undefined) this.open();
        this._buf += parts.join('');
        N.parseDoc(this[ID], this._buf); ver++;
        return;
      }
      const frag = wrap(N.parse(parts.join('')));
      // While the page's own scripts run, written markup lands where the parser was: after the script.
      const s = booted ? null : currentScript;
      if (s && s.parentNode) {
        if (writeFor !== s) { writeFor = s; writeRef = s.nextSibling; }
        insert(s.parentNode, frag, writeRef && writeRef.parentNode === s.parentNode ? writeRef : null);
      } else if (this.body) insert(this.body, frag, null);
    }
    writeln(...parts) { this.write(...parts, '\n'); }
    open() {
      if (this === document && !booted) return this;
      def(this, '_buf', '');
      for (const c of N.children(this[ID])) { removing(c); N.remove(c); }
      ver++;
      return this;
    }
    close() {
      if (this._buf === undefined) return;
      delete this._buf;
      runFrameScripts(this);
    }
  }
  mixin(Document, ParentNode, ParentMethods);
  class HTMLDocument extends Document {}
  for (const type in handlerProps) Object.defineProperty(Document.prototype, 'on' + type, handlerProps[type]);
  const document = wrap(0);
  Object.setPrototypeOf(document, HTMLDocument.prototype);
  def(document, 'readyState', 'loading');
  // ---------------------------------------------------------------- window
  const console = {};
  const show = (v, depth) => {
    if (typeof v === 'string') return depth ? JSON.stringify(v) : v;
    if (typeof v === 'function') return 'function ' + (v.name || '') + '()';
    if (v instanceof Error) return (v.name || 'Error') + ': ' + v.message;
    if (isNode(v)) return v.nodeType === 1 ? '<' + v.localName + '>' : v.nodeName;
    if (v !== null && typeof v === 'object' && depth < 2) {
      try {
        if (Array.isArray(v)) return '[' + v.map((x) => show(x, depth + 1)).join(', ') + ']';
        return '{' + Object.keys(v).map((k) => k + ': ' + show(v[k], depth + 1)).join(', ') + '}';
      } catch (e) { return '[object]'; }
    }
    try { return String(v); } catch (e) { return '[object]'; }
  };
  for (const k of ['log', 'info', 'warn', 'error', 'debug', 'trace']) console[k] = (...a) => N.log(a.map((v) => show(v, 0)).join(' '));
  for (const k of ['group', 'groupCollapsed', 'groupEnd', 'time', 'timeEnd', 'table', 'count', 'dir']) console[k] = () => {};
  console.assert = (ok, ...a) => { if (!ok) console.error('Assertion failed:', ...a); };
  // Timers run in virtual time: the clock jumps to each timer as it comes due.
  const timers = [];
  let nextTimer = 1, vnow = 0, seq = 0;
  const VIRTUAL_LIMIT = 20000;
  // In a window the page goes live after load: timers then follow the real clock.
  let real = false;
  function addTimer(fn, ms, args, repeat) {
    ms = Math.max(+ms || 0, repeat ? 4 : 0);
    if (real) vnow = N.now();
    const t = { id: nextTimer++, at: vnow + ms, seq: seq++, fn, args, every: repeat ? ms : -1 };
    timers.push(t);
    return t.id;
  }
  const clearTimer = (id) => { const i = timers.findIndex((t) => t.id === id); if (i >= 0) timers.splice(i, 1); };
  g.__tick = function () {
    if (!timers.length) return false;
    let best = 0;
    for (let i = 1; i < timers.length; i++) if (timers[i].at < timers[best].at || (timers[i].at === timers[best].at && timers[i].seq < timers[best].seq)) best = i;
    const t = timers[best];
    if (t.at > VIRTUAL_LIMIT) return false;
    vnow = Math.max(vnow, t.at);
    if (t.every >= 0) { t.at = vnow + t.every; t.seq = seq++; } else timers.splice(best, 1);
    try {
      if (typeof t.fn === 'function') t.fn.apply(g, t.args); else (0, eval)(String(t.fn));
    } catch (e) { report(e); }
    return true;
  };
  g.__goLive = function () {
    const now = N.now();
    for (const t of timers) t.at = now + Math.max(0, t.at - vnow);
    vnow = now; real = true;
  };
  // Run due timers for a few milliseconds; answer the wait until the next one, or -1 if none is queued.
  g.__pump = function () {
    const began = N.now();
    for (;;) {
      if (!timers.length) return -1;
      let best = 0;
      for (let i = 1; i < timers.length; i++) if (timers[i].at < timers[best].at || (timers[i].at === timers[best].at && timers[i].seq < timers[best].seq)) best = i;
      const t = timers[best], now = N.now();
      if (t.at > now) return t.at - now;
      if (now - began > 8) return 0;
      vnow = now;
      if (t.every >= 0) { t.at = now + t.every; t.seq = seq++; } else timers.splice(best, 1);
      try {
        if (typeof t.fn === 'function') t.fn.apply(g, t.args); else (0, eval)(String(t.fn));
      } catch (e) { report(e); }
    }
  };
  const KEY_CODES = { Enter: 13, Escape: 27, ' ': 32, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Backspace: 8, Tab: 9, Delete: 46, PageUp: 33, PageDown: 34, End: 35, Home: 36 };
  // Input from the window. Answers false when the page cancelled the default action.
  g.__input = function (kind, id, x, y, detail) {
    const trusted = (ev) => { ev.isTrusted = true; return ev; };
    if (kind === 'scroll') {
      g.scrollY = g.pageYOffset = y; g.scrollX = g.pageXOffset = x;
      dispatch(document, trusted(new Event('scroll', { bubbles: true })));
      return true;
    }
    if (kind === 'resize') {
      g.innerWidth = g.outerWidth = x; g.innerHeight = g.outerHeight = y;
      dispatch(g, trusted(new Event('resize')));
      return true;
    }
    if (kind === 'keydown' || kind === 'keyup') {
      const key = String(detail);
      const code = key.length === 1 ? (/[a-z]/i.test(key) ? 'Key' + key.toUpperCase() : /\d/.test(key) ? 'Digit' + key : key === ' ' ? 'Space' : '') : key;
      const keyCode = KEY_CODES[key] || (key.length === 1 ? key.toUpperCase().charCodeAt(0) : 0);
      const ev = trusted(new KeyboardEvent(kind, { bubbles: true, cancelable: true, view: g, key, code, keyCode }));
      ev.which = keyCode;
      return dispatch(document.activeElement || document, ev);
    }
    const target = id === null ? document.documentElement : wrap(id);
    if (!target) return true;
    // Text nodes are not event targets: the event goes to the element that holds them.
    const el = target.nodeType === 1 ? target : target.parentNode || document.documentElement;
    const init = { bubbles: true, cancelable: true, view: g, clientX: x, clientY: y - g.scrollY, screenX: x, screenY: y - g.scrollY, detail: 1 };
    if (kind !== 'click') {
      const ev = trusted(new MouseEvent(kind, init));
      ev.pageX = x; ev.pageY = y;
      return dispatch(el, ev);
    }
    const input = el.localName === 'input' ? el.type : '';
    const was = input === 'checkbox' || input === 'radio' ? el.checked : null;
    if (input === 'checkbox') el.checked = !was; else if (input === 'radio') el.checked = true;
    const ev = trusted(new MouseEvent('click', init));
    ev.pageX = x; ev.pageY = y;
    const go = dispatch(el, ev);
    if (!go && was !== null) el.checked = was;
    return go;
  };
  // ---------------------------------------------------------------- extensions
  // The `chrome` / `browser` object a content script sees, one per extension.
  const extApis = new Map();
  function extensionApi(id, manifestText, messagesText) {
    if (extApis.has(id)) return extApis.get(id);
    let manifest = {}, messages = {};
    try { manifest = JSON.parse(manifestText); messages = JSON.parse(messagesText); } catch (e) { report(e); }
    const lastError = { value: undefined };
    // Chrome's API takes a callback; Firefox's (and Chrome's from Manifest V3) returns a promise. Both work here.
    const answer = (cb, value) => { if (typeof cb === 'function') { addTimer(() => cb(value), 0, [], false); return undefined; } return Promise.resolve(value); };
    const event = () => { const fns = []; return { addListener(f) { if (!fns.includes(f)) fns.push(f); }, removeListener(f) { const i = fns.indexOf(f); if (i >= 0) fns.splice(i, 1); }, hasListener(f) { return fns.includes(f); }, _fns: fns }; };
    const changed = event();
    const area = (name) => {
      const read = () => { try { return JSON.parse(N.extGet(id))[name] || {}; } catch (e) { return {}; } };
      const write = (data, changes) => {
        let all = {};
        try { all = JSON.parse(N.extGet(id)); } catch (e) { /* start afresh */ }
        all[name] = data;
        N.extSet(id, JSON.stringify(all));
        if (Object.keys(changes).length) for (const f of changed._fns.slice()) { try { f(changes, name); } catch (e) { report(e); } }
      };
      return {
        get(keys, cb) {
          if (typeof keys === 'function') { cb = keys; keys = null; }
          const data = read(), out = {};
          if (keys === null || keys === undefined) Object.assign(out, data);
          else if (typeof keys === 'string') { if (keys in data) out[keys] = data[keys]; }
          else if (Array.isArray(keys)) { for (const k of keys) if (k in data) out[k] = data[k]; }
          else for (const k in keys) out[k] = k in data ? data[k] : keys[k];
          return answer(cb, out);
        },
        set(items, cb) {
          const data = read(), changes = {};
          for (const k in items) { changes[k] = { oldValue: data[k], newValue: items[k] }; data[k] = items[k]; }
          write(data, changes);
          return answer(cb);
        },
        remove(keys, cb) {
          const data = read(), changes = {};
          for (const k of [].concat(keys)) if (k in data) { changes[k] = { oldValue: data[k] }; delete data[k]; }
          write(data, changes);
          return answer(cb);
        },
        clear(cb) { const data = read(), changes = {}; for (const k in data) changes[k] = { oldValue: data[k] }; write({}, changes); return answer(cb); },
        getBytesInUse(keys, cb) { return answer(typeof keys === 'function' ? keys : cb, JSON.stringify(read()).length); },
        onChanged: event(),
      };
    };
    const scheme = manifest.browser_specific_settings || manifest.applications ? 'moz-extension' : 'chrome-extension';
    const api = {
      runtime: {
        id,
        get lastError() { return lastError.value; },
        getURL(path) { return scheme + '://' + id + '/' + String(path).replace(/^\//, ''); },
        getManifest() { return JSON.parse(manifestText); },
        // There is no background context yet: messages have no receiver.
        sendMessage(...a) { const cb = typeof a[a.length - 1] === 'function' ? a[a.length - 1] : null; return answer(cb, undefined); },
        connect() { return { name: '', postMessage() {}, disconnect() {}, onMessage: event(), onDisconnect: event() }; },
        onMessage: event(), onConnect: event(), onInstalled: event(), onStartup: event(),
      },
      storage: { local: area('local'), sync: area('sync'), session: area('session'), managed: area('managed'), onChanged: changed },
      i18n: {
        getMessage(name, subs) {
          const key = Object.keys(messages).find((k) => lower(k) === lower(String(name)));
          if (!key) return '';
          subs = subs === undefined ? [] : [].concat(subs);
          return String(messages[key].message || '').replace(/\$(\d)/g, (m, n) => (subs[n - 1] === undefined ? '' : subs[n - 1])).replace(/\$\$/g, '$');
        },
        getUILanguage() { return 'en-US'; },
        getAcceptLanguages(cb) { return answer(cb, ['en-US', 'en']); },
      },
      extension: { getURL(path) { return api.runtime.getURL(path); }, inIncognitoContext: false },
    };
    extApis.set(id, api);
    return api;
  }
  // Run an extension's content scripts: the document_start part now, the rest when __contentEnd is
  // called. Both parts are one function body, so they share top-level declarations with each other
  // and keep them out of the page's globals.
  const waiting = [];
  const Generator = Object.getPrototypeOf(function* () {}).constructor;
  g.__content = function (id, manifestText, messagesText, start, end, name) {
    const api = extensionApi(id, manifestText, messagesText);
    const step = (run) => { try { run.next(); } catch (e) { console.error('[extension ' + name + ']'); report(e); } };
    try {
      const run = new Generator('chrome', 'browser', start + '\n;yield;\n' + end).call(g, api, api);
      step(run);
      waiting.push(() => step(run));
    } catch (e) { console.error('[extension ' + name + ']'); report(e); }
  };
  g.__contentEnd = function () { for (const f of waiting.splice(0)) f(); };
  g.__setCurrentScript = function (id) { currentScript = id === null ? null : wrap(id); };
  g.__fireLoad = function () {
    booted = true;
    document.readyState = 'interactive';
    dispatch(document, new Event('readystatechange'));
    dispatch(document, new Event('DOMContentLoaded', { bubbles: true }));
    document.readyState = 'complete';
    dispatch(document, new Event('readystatechange'));
    const body = document.body;
    if (typeof g.onload !== 'function' && body) {
      const src = N.getAttr(body[ID], 'onload');
      if (src !== null) { try { g.onload = new Function('event', src); } catch (e) { report(e); } }
    }
    for (const f of N.query(0, 'iframe, object', false) || []) { const el = wrap(f); if (!el._ran) { def(el, '_ran', true); try { if (el.contentDocument) dispatch(el, new Event('load')); } catch (e) { report(e); } } }
    dispatch(g, new Event('load'));
    dispatch(g, new Event('pageshow'));
  };
  const href = N.env('url');
  const loc = urlParts(href);
  const location = Object.assign({}, loc, { assign(u) { N.navigate(String(u)); }, replace(u) { N.navigate(String(u)); }, reload() { N.navigate(href); }, toString() { return href; } });
  Object.defineProperty(location, 'href', { get() { return href; }, set(u) { N.navigate(String(u)); }, enumerable: true, configurable: true });
  class XMLHttpRequest extends EventTarget {
    constructor() { super(); this.readyState = 0; this.status = 0; this.statusText = ''; this.responseText = ''; this.response = ''; this.responseType = ''; this.responseXML = null; this.withCredentials = false; }
    open(method, url, async) { def(this, '_url', String(url)); def(this, '_async', async !== false); def(this, '_type', ''); this._state(1); }
    setRequestHeader() {}
    overrideMimeType() {}
    abort() {}
    getResponseHeader(n) { return lower(n) === 'content-type' ? this._type : null; }
    getAllResponseHeaders() { return this._type ? 'content-type: ' + this._type + '\r\n' : ''; }
    _state(s) { this.readyState = s; dispatch(this, new Event('readystatechange')); }
    send() {
      const run = () => {
        const r = N.fetch(this._url);
        if (r === null) { this._state(4); dispatch(this, new Event('error')); dispatch(this, new Event('loadend')); return; }
        this.status = r[0]; this.statusText = 'OK'; this._type = r[1]; this.responseText = r[2];
        this.response = this.responseType === 'json' ? JSON.parse(r[2]) : r[2];
        this._state(2); this._state(3); this._state(4);
        dispatch(this, new Event('load')); dispatch(this, new Event('loadend'));
      };
      if (this._async) addTimer(run, 0, [], false); else run();
    }
  }
  Object.assign(XMLHttpRequest, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
  Object.assign(XMLHttpRequest.prototype, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
  const win = {
    window: g, self: g, top: g, parent: g, frames: g, document, location, console,
    navigator: { userAgent: 'Mozilla/5.0 (compatible; browser/0.1)', appName: 'Netscape', appCodeName: 'Mozilla', appVersion: '5.0', product: 'Gecko',
      platform: '', vendor: '', language: 'en-US', languages: ['en-US', 'en'], onLine: true, cookieEnabled: false, javaEnabled() { return false; } },
    screen: { width: N.env('width'), height: N.env('height'), availWidth: N.env('width'), availHeight: N.env('height'), colorDepth: 24, pixelDepth: 24 },
    innerWidth: N.env('width'), innerHeight: N.env('height'), outerWidth: N.env('width'), outerHeight: N.env('height'),
    devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0, name: '', closed: false, length: 0, frameElement: null, opener: null,
    performance: { now() { return N.now(); }, timeOrigin: Date.now() },
    setTimeout(fn, ms, ...args) { return addTimer(fn, ms, args, false); },
    setInterval(fn, ms, ...args) { return addTimer(fn, ms, args, true); },
    clearTimeout: clearTimer, clearInterval: clearTimer,
    requestAnimationFrame(fn) { return addTimer(() => fn(N.now()), 16, [], false); },
    cancelAnimationFrame: clearTimer,
    queueMicrotask(fn) { Promise.resolve().then(fn); },
    getComputedStyle: computedStyle,
    scrollTo(x, y) { N.scrollTo(typeof x === 'object' && x !== null ? x.top : y); },
    scrollBy(x, y) { N.scrollTo(g.scrollY + (+(typeof x === 'object' && x !== null ? x.top : y) || 0)); },
    scroll(x, y) { N.scrollTo(typeof x === 'object' && x !== null ? x.top : y); }, focus() {}, blur() {}, close() {}, stop() {},
    addEventListener: EventTarget.prototype.addEventListener, removeEventListener: EventTarget.prototype.removeEventListener,
    dispatchEvent: EventTarget.prototype.dispatchEvent,
    Node, Element, HTMLElement, HTMLUnknownElement, Document, HTMLDocument, DocumentFragment, DocumentType, CharacterData, Text, Comment, Attr,
    NodeList, HTMLCollection, NamedNodeMap, DOMTokenList, DOMException, DOMImplementation, NodeFilter, NodeIterator, TreeWalker,
    Event, CustomEvent, UIEvent, MouseEvent, KeyboardEvent, EventTarget, XMLHttpRequest, Range, DOMRect, DOMRectReadOnly, ValidityState, FileList,
    StyleSheet, CSSStyleSheet, CSSRule, CSSRuleList, StyleSheetList,
    Image: function Image(w, h) { const i = document.createElement('img'); if (w !== undefined) i.width = w; if (h !== undefined) i.height = h; return i; },
    Option: function Option(text, value) { const o = document.createElement('option'); if (text !== undefined) o.textContent = text; if (value !== undefined) o.value = value; return o; },
  };
  win.Image.prototype = ifaces.HTMLImageElement.prototype;
  win.Option.prototype = ifaces.HTMLOptionElement.prototype;
  for (const k in win) def(g, k, win[k]);
  Object.defineProperty(g, 'location', { get() { return location; }, set(u) { N.navigate(String(u)); }, configurable: true });
  for (const k in svgClasses) def(g, k, svgClasses[k]);
  g.Window = function Window() { throw new TypeError('Illegal constructor'); };
})(globalThis);
