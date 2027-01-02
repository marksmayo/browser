// The DOM API, written on top of the native node primitives (see js.rs).
(function (g) {
  // What the language brings.
  const native = new Set(Object.getOwnPropertyNames(g));
  const N = {};
  for (const k of ['type', 'name', 'parent', 'children', 'data', 'setData', 'text', 'getAttr', 'setAttr', 'removeAttr', 'attrNames',
    'stop', 'loaded', 'cssGrid', 'intact', 'formValue', 'states', 'docKind', 'beXml', 'parseXml', 'xmlOf', 'xmlPiece', 'writeXml', 'prefix', 'createNs', 'createPi', 'cdata', 'attrNs', 'nameAttr', 'findAttr', 'byTag', 'byTagNs', 'nsOf', 'prefixOf', 'sheetPis', 'sheetPi', 'xpathNames', 'xpath', 'create', 'insert', 'remove', 'clone', 'parse', 'serialize', 'query', 'byId', 'beside', 'end', 'matches', 'log', 'now', 'env', 'resolve', 'fetch', 'computed', 'loadDoc', 'checked', 'setChecked', 'doctype', 'ns', 'parseDoc', 'setSheet', 'navigate', 'keep', 'scrollTo', 'port', 'scrollPart', 'scrolled', 'seen', 'hit', 'extGet', 'extSet', 'value', 'setValue', 'resetValue', 'validity', 'custom', 'setCustom', 'rect', 'rects', 'svg', 'urlParse', 'random', 'digest', 'storeGet', 'storeSet', 'setUrl', 'historyGo', 'media', 'cssSupports', 'cssExpand', 'activation', 'submit', 'focus', 'selection', 'setSelection', 'selected', 'select', 'animate', 'send', 'arrived', 'busy', 'csp', 'cspTake', 'image', 'settleImages', 'module', 'socket', 'listen', 'say', 'cookies', 'setCookie', 'cv', 'cvs', 'cvDraw', 'cvPattern', 'cvRead', 'cvWrite', 'cvEncode', 'cvDecode', 'world', 'runIn', 'dropDoc', 'importMap', 'attachShadow', 'shadow', 'host', 'up', 'top', 'tpl', 'assigned', 'slotOf', 'allUnder', 'adopt', 'shadowed', 'textRects', 'utf8', 'fromUtf8', 'bytes', 'byteString', 'base64', 'unbase64', 'holds', 'pack', 'worker', 'tellWorker', 'endWorker', 'workerPost', 'workerError', 'workerClose', 'portPair', 'portHere', 'portLeaves', 'portSay', 'blobPut', 'blobGet', 'blobDrop', 'jobs', 'rest', 'dbOrigin', 'dbLock', 'dbClose', 'dbVersion', 'dbOthers', 'dbConnect', 'dbDestroy', 'dbList', 'dbSchema', 'dbBegin', 'dbReady', 'dbEnd', 'dbChange', 'dbNext', 'dbBump', 'dbPut', 'dbEntry', 'dbDelete', 'dbCount', 'dbWalk', 'docScroll', 'docSize', 'aim', 'farOpen', 'farClose', 'farGive', 'farPart', 'frameBox', 'box', 'viewOf', 'who', 'mayGo', 'permits', 'openTab', 'stranger', 'farNews', 'serviceFile', 'sw', 'hoard', 'fonts', 'fontData', 'pdfOpen', 'picked', 'pick', 'pickedText', 'pickedHtml', 'pickedHand', 'pickMove', 'clipMay', 'clipPut', 'clipOffer', 'clipPasted', 'clipAsk', 'clipMayRead', 'clipRead', 'find', 'rtc', 'rtcLoad', 'audio', 'audioLoad', 'audioWorklet', 'audioWorld', 'mediaLoad', 'pdfAsk', 'entry', 'ticked', 'dateNumber', 'dateText', 'steps', 'fault', 'complain', 'openPicker', 'files', 'setFiles', 'keepFile', 'fileBytes', 'dialog', 'farSay', 'farAway', 'farIn', 'framesIn', 'framesNew', 'places', 'walkUp', 'farHop', 'farState', 'edFile', 'edMode', 'edHost', 'edAt', 'edStep', 'edDesign', 'edColour', 'edFieldWas', 'edFieldPast', 'edComposing', 'edFieldTurn']) {
    N[k] = g['__' + k];
    try { delete g['__' + k]; } catch (e) { /* stays as a harmless global */ }
  }
  // ---------------------------------------------------------------- who the page is
  // Its origin, which is 'null' if it is like no other: then the page keeps nothing, and is of the same origin as nobody.
  const HOME = N.env('origin'), opaque = N.env('opaque');
  // Is the page, or a document in a frame of it, denied anything by a `sandbox`? What is, by bits (sandbox.rs).
  let boxed = N.env('box') !== 0;
  const TOKENS = { popups: 2, forms: 32, scripts: 64, automatic: 128, modals: 512, downloads: 1024 };
  const barred = (doc, what) => boxed && (N.box(frameDocs.has(doc[ID]) ? doc[ID] : 0) & TOKENS[what]) !== 0;
  const notHere = (what) => { throw new DOMException(`${what} is not for a document without an origin of its own: it is in a sandbox without allow-same-origin, or came from a data: address`, 'SecurityError'); };
  // What relative addresses are taken against where the page's own address is none.
  const homeBase = () => { const u = N.env('url'); return /^about:/.test(u) ? document.baseURI : u; };
  // ---------------------------------------------------------------- content security policy
  // The platform's own use of these is not the page's, and is not held to the page's policy.
  const realEval = g.eval, RealFunction = g.Function;
  let cspOn = false, cspDue = false;
  // The document an element's policy is that of: 0 is the page, else the document of a frame.
  const cspDoc = (el) => (el && frameDocs.size && el.ownerDocument && frameDocs.has(el.ownerDocument[ID]) ? el.ownerDocument[ID] : 0);
  // The document whose script is asking for something over the network, while it asks: a frame's, or none for the page's.
  let cspFrom;
  function asking(doc, f) { const was = cspFrom; cspFrom = { ownerDocument: doc }; try { return f(); } finally { cspFrom = was; } }
  function cspAsk(kind, what, nonce, byScript, el) {
    if (!cspOn) return true;
    const ok = N.csp(kind, String(what), nonce === null || nonce === undefined ? null : String(nonce), byScript ? 1 : 0, cspDoc(el));
    if (!cspDue) { cspDue = true; addTimer(cspFlush, 0, [], false); }
    return ok;
  }
  // Tell the page of what its policy refused.
  function cspFlush() {
    cspDue = false;
    const list = cspOn ? N.cspTake() : null;
    if (!list) return;
    for (const v of JSON.parse(list)) {
      try {
        dispatch(v.doc ? wrap(v.doc) : document || g, new SecurityPolicyViolationEvent('securitypolicyviolation', { bubbles: true, composed: true, documentURI: document ? document.URL : g.location.href, referrer: document ? document.referrer : '', blockedURI: v.blocked,
          violatedDirective: v.effective, effectiveDirective: v.effective, originalPolicy: v.policy, disposition: v.enforced ? 'enforce' : 'report', statusCode: 200, lineNumber: v.line }));
      } catch (e) { report(e); }
    }
  }
  // Text is not turned into code in a world whose document's policy does not allow it.
  function cspGuard(view, docId) {
    if (!N.csp('guards', '', null, 0, docId)) return;
    const ask = () => { const ok = N.csp('eval', '', null, 0, docId); if (!cspDue) { cspDue = true; addTimer(cspFlush, 0, [], false); } return ok; };
    const refused = () => new view.EvalError("Refused to evaluate a string as JavaScript because 'unsafe-eval' is not an allowed source of script in the page's Content Security Policy");
    const evalWas = view.eval, FunctionWas = view.Function;
    view.eval = function (x) { if (typeof x !== 'string') return x; if (!ask()) throw refused(); return evalWas(x); };
    const F = function Function(...a) { if (!ask()) throw refused(); return FunctionWas(...a); };
    F.prototype = FunctionWas.prototype;
    try { Object.defineProperty(FunctionWas.prototype, 'constructor', { value: F, writable: true, configurable: true }); } catch (e) { /* it stays */ }
    view.Function = F;
    // The makers of async functions and generators have no names, and are reached through what they make.
    let made = [];
    try { made = FunctionWas('return [async function () {}, function* () {}, async function* () {}]')(); } catch (e) { /* none of them here */ }
    for (const f of made) {
      const proto = Object.getPrototypeOf(f), Was = proto && proto.constructor;
      if (typeof Was !== 'function' || Was === F || proto === FunctionWas.prototype) continue;
      const G = function (...a) { if (!ask()) throw refused(); return Reflect.construct(Was, a); };
      G.prototype = proto;
      try { Object.defineProperty(proto, 'constructor', { value: G, writable: true, configurable: true }); } catch (e) { /* it stays */ }
    }
  }
  g.__cspOn = function () {
    cspOn = true;
    cspGuard(g, 0);
  };
  const ID = Symbol('node');
  const HTML_NS = 'http://www.w3.org/1999/xhtml';
  const SVG_NS = 'http://www.w3.org/2000/svg';
  const cache = new Map();
  // Has there been a document of XML, an element with a prefix, a document besides the page's? Until then nothing asks.
  let xmlSeen = false, prefixSeen = false, docsMade = false;
  // Is a node of a document that is XML, where names are as they are written?
  const inXml = (n) => xmlSeen && !!(typeOf(n) === 9 ? n : n.ownerDocument)._xml;
  let ver = 0; // bumped on every tree mutation; live collections recompute when it changes
  const def = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: false });
  // Names of the web's formats have two cases for the letters of ASCII only.
  // Those met before are remembered, as the same few are asked for all the time.
  const cased = (from, to) => {
    const known = new Map();
    return (s) => {
      s = String(s);
      let t = known.get(s);
      if (t === undefined) { t = s.replace(from, to); if (s.length < 40 && known.size < 2000) known.set(s, t); }
      return t;
    };
  };
  const lower = cased(/[A-Z]+/g, (m) => m.toLowerCase()), upper = cased(/[a-z]+/g, (m) => m.toUpperCase());
  // ---------------------------------------------------------------- mutation hooks
  // MutationObserver and custom elements need to hear about every change. The natives are wrapped
  // once; until something asks to watch, each call costs one boolean test.
  let watching = false;
  const raw = { setAttr: N.setAttr, removeAttr: N.removeAttr, insert: N.insert, remove: N.remove, setData: N.setData };
  const around = (id) => { const p = N.parent(id); if (p === null) return [null, null, null]; if (!observers.size) return [p, null, null]; const k = N.children(p), i = k.indexOf(id); return [p, i > 0 ? k[i - 1] : null, i + 1 < k.length ? k[i + 1] : null]; };
  N.setAttr = (id, name, value) => {
    if (!watching) return raw.setAttr(id, name, value);
    const old = N.getAttr(id, name);
    raw.setAttr(id, name, value);
    attrMutated(id, name, old);
  };
  N.removeAttr = (id, name) => {
    if (!watching) return raw.removeAttr(id, name);
    const old = N.getAttr(id, name);
    raw.removeAttr(id, name);
    if (old !== null) attrMutated(id, name, old);
  };
  N.insert = (parent, child, ref) => {
    if (!watching) return raw.insert(parent, child, ref);
    const from = around(child);
    raw.insert(parent, child, ref);
    if (from[0] !== null) childMutated(from[0], [], [child], from[1], from[2]);
    const to = around(child);
    childMutated(parent, [child], [], to[1], to[2]);
  };
  N.remove = (id) => {
    if (!watching) return raw.remove(id);
    const from = around(id);
    raw.remove(id);
    if (from[0] !== null) childMutated(from[0], [], [id], from[1], from[2]);
  };
  N.setData = (id, value) => {
    if (!watching) return raw.setData(id, value);
    const old = N.data(id);
    raw.setData(id, value);
    dataMutated(id, old);
  };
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
    composedPath() { return this._path ? seenFrom(this._path, this.currentTarget) : []; }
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
      this.which = /^(mouse|pointer)(move|over|out|enter|leave)$/.test(type) && !this.buttons ? 0 : this.button + 1;
    }
    initMouseEvent(type, bubbles, cancelable, view, detail, sx, sy, cx, cy, ctrl, alt, shift, meta, button, related) {
      this.initUIEvent(type, bubbles, cancelable, view, detail);
      Object.assign(this, { screenX: sx, screenY: sy, clientX: cx, clientY: cy, ctrlKey: !!ctrl, altKey: !!alt, shiftKey: !!shift, metaKey: !!meta, button: button, relatedTarget: related });
    }
  }
  class KeyboardEvent extends UIEvent {
    constructor(type, init) {
      super(type, init); init = init || {};
      this.key = init.key || ''; this.code = init.code || ''; this.keyCode = init.keyCode || 0; this.charCode = init.charCode || 0; this.which = init.which || this.keyCode || this.charCode; this.location = init.location || 0; this.isComposing = !!init.isComposing;
      for (const k of ['ctrlKey', 'shiftKey', 'altKey', 'metaKey', 'repeat']) this[k] = !!init[k];
    }
  }
  // A worker's errors go on to the page.
  let passOn = null;
  function report(e, view) {
    const w = view || g;
    try {
      const at = /([^\s()]+):(\d+):(\d+)\)?\s*$/m.exec(e && typeof e.stack === 'string' ? e.stack : '') || [];
      const ev = new ErrorEvent('error', { filename: at[1], lineno: +at[2] || 0, colno: +at[3] || 0, message: 'Uncaught ' + (e && e.message !== undefined ? (e.name || 'Error') + ': ' + e.message : String(e)), error: e, cancelable: true });
      if (typeof w.onerror === 'function' && w.onerror(ev.message, ev.filename, ev.lineno, ev.colno, e) === true) return;
      const map = listeners.get(w), list = map && map.get('error');
      if (list && list.length) { dispatch(w, ev); if (ev.defaultPrevented) return; }
      if (passOn) passOn(ev);
    } catch (x) { /* fall through to the console */ }
    try { const stack = e && e.stack ? String(e.stack) : ''; console.error('Uncaught ' + (stack && stack.includes(e.message) ? '' : e && e.message !== undefined ? (e.name || 'Error') + ': ' + e.message + '\n' : stack ? '' : e) + stack); } catch (x) { /* nothing more to do */ }
  }
  // The function an on<event> attribute stands for, in the world of the document it is in.
  function compile(el, src) {
    const doc = frameDocs.size ? el.ownerDocument : document;
    if (barred(doc, 'scripts')) return null;
    if (cspOn && !cspAsk('script-attr', src, null, false, el)) return function () {};
    return doc === document || !frameDocs.has(doc[ID]) ? new RealFunction('event', src) : new (viewOf(doc).Function)('event', src);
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
        if (src !== null) { try { h = compile(cur, src); } catch (e) { report(e); } }
      }
      if (typeof h === 'function') {
        try { if (h.call(cur, ev) === false) ev.preventDefault(); } catch (e) { def(ev, '_threw', true); report(e); }
        N.rest();
      }
    }
    if (!list) return;
    for (const l of list.slice()) {
      if (l.removed || ev._stopNow) continue;
      if (l.capture !== capturePhase) continue;
      if (l.once) removeListener(cur, ev.type, l.fn, l.capture);
      try {
        if (typeof l.fn === 'function') l.fn.call(cur, ev);
        else l.fn.handleEvent(ev);
      } catch (e) { def(ev, '_threw', true); report(e); }
      N.rest();
    }
  }
  function removeListener(t, type, fn, capture) {
    const map = listeners.get(t);
    const list = map && map.get(type);
    if (!list) return;
    const i = list.findIndex((l) => l.fn === fn && l.capture === capture);
    if (i >= 0) { list[i].removed = true; list.splice(i, 1); }
  }
  // ---------------------------------------------------------------- shadow trees
  const treeRoot = (id) => { for (let p = N.parent(id); p !== null; p = N.parent(id)) id = p; return id; };
  // Is `id` in the tree of `root`, or in a shadow tree under it?
  const holds = (root, id) => { for (let p = id; p !== null; p = N.up(p)) if (p === root) return true; return false; };
  // What stands for a node in the eyes of `viewer`: itself, or the host of the shadow tree it is hidden in.
  function retarget(node, viewer) {
    let id = node[ID];
    for (;;) {
      const root = treeRoot(id), host = N.host(root);
      if (host === null || (viewer[ID] !== undefined && holds(root, viewer[ID]))) return wrap(id);
      id = host;
    }
  }
  // The part of an event's path that is open to `viewer`: closed shadow trees keep theirs hidden.
  function seenFrom(path, viewer) {
    if (!N.shadowed()) return path.slice();
    return path.filter((n) => {
      if (n[ID] === undefined) return true;
      for (let r = treeRoot(n[ID]), h = N.host(r); h !== null; r = treeRoot(h), h = N.host(r)) {
        if (!N.shadow(h)[1] && !(viewer && viewer[ID] !== undefined && holds(r, viewer[ID]))) return false;
      }
      return true;
    });
  }
  function dispatch(target, ev) {
    if (!(ev instanceof Event)) throw new TypeError('not an Event');
    if (ev._dispatching || !ev._init) fail('InvalidStateError');
    ev._dispatching = true; ev._stop = false; ev._stopNow = false;
    const path = [target], seen = [target];
    const other = ev.relatedTarget, others = other && other[ID] !== undefined && N.shadowed() ? [] : null;
    if (target[ID] !== undefined) {
      const shadows = N.shadowed();
      let id = target[ID], end = target;
      if (others) others.push(retarget(other, target));
      for (;;) {
        let next = shadows ? N.slotOf(id) : null;
        if (next === null) next = N.parent(id);
        if (next === null && shadows) {
          const host = N.host(id);
          if (host === null || (!ev.composed && treeRoot(target[ID]) === id)) break;
          next = host;
        }
        if (next === null) break;
        id = next; end = wrap(id);
        let as = seen[seen.length - 1];
        // Leaving a shadow tree, what happened inside it is said to have happened to its host.
        if (shadows && as !== end && N.host(treeRoot(as[ID])) === id) as = end;
        if (others) { const o = retarget(other, end); if (o === as && other !== target) break; others.push(o); }
        path.push(end); seen.push(as);
      }
      const view = ev.type === 'load' ? null : end === document ? g : end._view;
      if (view) { path.push(view); seen.push(seen[seen.length - 1]); if (others) others.push(others[others.length - 1]); }
    } else for (let up = target._up; up; up = up._up) { path.push(up); seen.push(target); }
    def(ev, '_path', path);
    const at = (i, capture) => {
      ev.target = seen[i];
      if (others) ev.relatedTarget = others[i];
      ev.eventPhase = seen[i] === path[i] ? 2 : capture ? 1 : 3;
      invoke(path[i], ev, capture);
    };
    for (let i = path.length - 1; i >= 0 && !ev._stop; i--) at(i, true);
    for (let i = 0; i < path.length && !ev._stop; i++) if (ev.bubbles || seen[i] === path[i]) at(i, false);
    const last = seen[seen.length - 1];
    ev.target = last;
    if (others && N.host(treeRoot(last[ID])) !== null) ev.target = ev.relatedTarget = null;
    def(ev, '_path', null);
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
  class HTMLAllCollection extends HTMLCollection {}
  const byName = (list, k) => list.find((e) => e.id === k || e.getAttribute('name') === k);
  const nodes = (ids) => ids.map(wrap);
  const staticList = (arr) => { const l = Object.create(NodeList.prototype); arr.forEach((v, i) => { l[i] = v; }); def(l, 'length', arr.length); return l; };
  // ---------------------------------------------------------------- tree mutation
  const iterators = [];
  let booted = false;
  // Scripts added to the document by other scripts run asynchronously, in insertion order.
  // One whose `async` was switched off keeps its place among others like it.
  const inOrder = [];
  // Markup set as text (innerHTML and its kin) is not a way to run scripts: those in it count as having run.
  function parseInert(html, tag, ns) {
    const frag = N.parse(html, tag, ns);
    if (/<script/i.test(html)) for (const id of N.query(frag, 'script', false) || []) def(wrap(id), '_ran', true);
    return frag;
  }
  // Where the code of a script is, if not in it: a drawing's says so as its links do.
  const scriptSrc = (el) => { if (N.ns(el[ID]) !== SVG_NS) return el.getAttribute('src'); const v = el.getAttribute('href'); return v !== null ? v : el.getAttributeNS('http://www.w3.org/1999/xlink', 'href'); };
  const isScript = (id) => { const ns = N.ns(id); return ns === null || ns === SVG_NS; };
  // Take up a script that has come into a page. One that holds its code runs there and then, before
  // what put it in goes on; one without any waits for it.
  function prepare(el) {
    if (el._ran || (boxed && barred(el.ownerDocument, 'scripts'))) return;
    const src = scriptSrc(el);
    if (src === null && !el.textContent) { if (!el._empty) def(el, '_empty', true); return; }
    def(el, '_ran', true);
    if (src !== null || lower(el.getAttribute('type') || '').trim() === 'module') addTimer(() => runScript(el), 0, [], false); else runScript(el);
  }
  function runScript(el) {
    if (!isScript(el[ID])) return;
    const kind = lower(el.getAttribute('type') || '').trim(), mod = kind === 'module';
    if (kind && !mod && !/javascript|ecmascript/.test(kind)) return;
    if (!mod && el.hasAttribute('nomodule')) return;
    const src = scriptSrc(el);
    if (cspOn) {
      const nonce = el.getAttribute('nonce');
      // What a script wrote into the page as markup is the page's own markup, and not vouched for by the script.
      const by = !el._written;
      if (src === null ? !cspAsk('script-inline', el.textContent, nonce, by, el) : !cspAsk('script-url', N.resolve(src, el[ID]), nonce, by, el)) {
        if (src !== null) addTimer(() => dispatch(el, new Event('error')), 0, [], false);
        return;
      }
    }
    const run = (code, url) => {
      if (code === null) { dispatch(el, new Event('error')); return; }
      if (mod) { runModule(el, code, url); return; }
      runCode(el, code, url);
      if (src !== null) dispatch(el, new Event('load'));
    };
    if (src === null) { run(el.textContent, el.baseURI); return; }
    const url = N.resolve(src, el[ID]);
    const slot = el._inOrder ? { done: false, go: null } : null;
    if (slot) inOrder.push(slot);
    transferLater(url, 'GET', [], null, mod ? 'cors' : 'script', 'same-origin', (r) => {
      const go = () => run(r === null || r.status >= 400 || !intact(r, el.getAttribute('integrity')) ? null : decodeText(r), r === null ? url : r.url);
      if (!slot) { go(); return; }
      slot.go = go;
      while (inOrder.length && inOrder[0].go) inOrder.shift().go();
    }, 'script');
  }
  // Is an answer what the digests of an `integrity` say it must be?
  const intact = (r, wanted) => !wanted || !/\S/.test(wanted) || N.intact(r.bytes.buffer, r.bytes.byteOffset, r.bytes.byteLength, String(wanted));
  function runCode(el, code, url) {
    const doc = frameDocs.size ? el.ownerDocument : document, prev = currentScript;
    currentScript = el;
    try { if (doc === document || !frameDocs.has(doc[ID])) realEval(code); else N.runIn(viewOf(doc), code, url); } catch (e) { report(e, viewOf(doc)); }
    currentScript = prev;
  }
  function runModule(el, code, url) {
    const doc = frameDocs.size ? el.ownerDocument : document;
    let done;
    try { done = N.module(code, url, frameDocs.has(doc[ID]) ? viewOf(doc) : null); } catch (e) { report(e); return; }
    if (done && done.then) return done.then(() => { if (el && el.hasAttribute('src')) dispatch(el, new Event('load')); }, (e) => { report(e); if (el && el.hasAttribute('src')) dispatch(el, new Event('error')); });
  }
  // ---------------------------------------------------------------- images
  // Elements to be told when their image is here.
  const awaited = new Set();
  function imageChanged(el) {
    const st = N.image(el[ID]);
    if (st === null || el._img === st[3]) return;
    def(el, '_img', st[3]);
    if (st[0] === 0) { awaited.delete(el); return; }
    awaited.add(el);
    if (st[0] > 1) addTimer(checkImages, 0, [], false);
  }
  function checkImages() {
    for (const el of [...awaited]) {
      const st = N.image(el[ID])[0];
      if (st === 1) continue;
      awaited.delete(el);
      if (st > 1) dispatch(el, new Event(st === 2 ? 'load' : 'error'));
    }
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
  // `selections` is what selection.js makes: the selections of documents, which move with what is in them.
  const ranges = [], selections = { moved() {}, field() {} };
  const stir = () => { for (const r of ranges) if (r._own) selections.moved(r._own, false); };
  const indexOf = (n) => siblings(n).indexOf(n[ID]);
  const nodeLen = (n) => { const t = typeOf(n); return t === 3 || t === 7 || t === 8 ? N.data(n[ID]).length : t === 10 ? 0 : N.children(n[ID]).length; };
  // Keep iterators and live ranges valid when a node is about to leave its parent.
  function removing(id) {
    for (const it of iterators) it._removing(id);
    if (frameDocs.size) for (const doc of [...frameDocs.values()]) { const el = doc._frame; if (el[ID] === id || inside(id, el[ID])) unloadFrame(el); }
    if (mediaRead) shared.mediaLeft();
    if (farEls.size) for (const el of [...farEls]) if (el[ID] === id || inside(id, el[ID])) unloadFrame(el);
    if (!ranges.length) return;
    const node = wrap(id), parent = wrap(N.parent(id)), i = N.children(parent[ID]).indexOf(id);
    for (const r of ranges) {
      for (const end of ['s', 'e']) {
        if (ancestorOrSelf(node, r[end + 'c'])) { r[end + 'c'] = parent; r[end + 'o'] = i; } else if (r[end + 'c'] === parent && r[end + 'o'] > i) r[end + 'o']--;
      }
    }
    stir();
  }
  function inserting(parent, ref, count) {
    if (!ranges.length) return;
    const i = ref === null ? N.children(parent[ID]).length : N.children(parent[ID]).indexOf(ref);
    for (const r of ranges) for (const end of ['s', 'e']) if (r[end + 'c'] === parent && r[end + 'o'] > i) r[end + 'o'] += count;
    stir();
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
    stir();
  }
  // ---------------------------------------------------------------- frames
  // The documents in frames, by node id. Each has a window that is the global object of a world of
  // its own, made when something first asks for it.
  const frameDocs = new Map(), platform = [];
  function loadFrame(el) {
    if (el._ran) return;
    def(el, '_ran', true);
    addTimer(() => {
      if (!el.isConnected) return;
      const doc = frameDocument(el);
      if (doc) whenRead(doc, () => { if (el._cdoc === doc && !hushed(doc)) { def(el, '_there', true); dispatch(el, new Event('load')); } });
      // The page of another origin says when it is there.
      else if (farEls.has(el)) return;
      else if (el.localName === 'iframe' && !N.env('halted')) dispatch(el, new Event('load'));
    }, 0, [], false);
  }
  function unloadFrame(el) {
    const doc = el._cdoc;
    delete el._cdoc; delete el._ran; delete el._there;
    N.framesNew();
    if (farEls.delete(el)) { N.farClose(el[ID]); delete el._farLoad; }
    if (!doc) return;
    const view = doc._view, held = document._active;
    // What had the keys in it has them no more.
    if (focusDoc === doc || (held && held.ownerDocument === doc)) { document._active = null; focusDoc = document; N.focus(null, document[ID]); }
    if (view) for (let i = timers.length - 1; i >= 0; i--) if (timers[i].view === view) timers.splice(i, 1);
    for (const c of doc._sounds || []) { const ctx = c.deref(); if (ctx) shared.endSound(ctx); }
    frameDocs.delete(doc[ID]);
    registries.delete(doc[ID]);
    N.dropDoc(doc[ID]);
    for (const inner of [...frameDocs.values()]) if (inside(doc[ID], inner._frame[ID])) unloadFrame(inner._frame);
    for (const inner of [...farEls]) if (inside(doc[ID], inner[ID])) unloadFrame(inner);
  }
  // How far what a node is in is scrolled: the page by its window, and a document in a frame by itself.
  const inFrame = (n) => { if (!frameDocs.size) return null; const d = n instanceof Document ? n : n.ownerDocument; return d && d !== document && frameDocs.has(d[ID]) ? d : null; };
  const goneX = (n) => (inFrame(n) ? 0 : g.scrollX), goneY = (n) => { const d = inFrame(n); return d ? N.docScroll(d[ID]) : g.scrollY; };
  const homeView = (n) => { const d = inFrame(n); return d ? viewOf(d) || g : g; };
  function frameTo(doc, y) { const was = N.docScroll(doc[ID]); if (N.docScroll(doc[ID], +y || 0) !== was) scrolledPart(doc); }
  // Show the part of a frame's document that its address names.
  function frameFragment(doc, outward) {
    const i = doc._url.indexOf('#');
    let id = i < 0 ? '' : doc._url.slice(i + 1), at = null;
    try { id = decodeURIComponent(id); } catch (e) { /* as it stands */ }
    if (id) at = doc.getElementById(id) || doc.querySelector('a[name="' + CSS.escape(id) + '"]');
    N.aim(doc[ID], at ? at[ID] : null);
    if (at) bringUp(at, 'start', 'nearest', outward); else if (i >= 0 && /^(top)?$/i.test(id)) frameTo(doc, 0);
  }
  // How far to go for what is from a to b to be seen from c to d.
  const need = (how, a, b, c, d) => how === 'start' ? a - c : how === 'end' ? b - d : how === 'center' ? (a + b - c - d) / 2 : a < c || b - a > d - c ? a - c : b > d ? b - d : 0;
  // Scroll the boxes around an element, its document and, if `outward`, those the document is in, to show it.
  function bringUp(el, way, across, outward) {
    let rect = () => el.getBoundingClientRect();
    for (let at = el; ;) {
      for (let p = N.up(at[ID]); p !== null; p = N.up(p)) {
        if (N.type(p) !== 1) continue;
        const box = wrap(p);
        if (isRootBox(box) || box === box.ownerDocument.body || N.computed(p, 'overflow') === 'visible') continue;
        const a = rect(), b = box.getBoundingClientRect(), x = b.left + box.clientLeft, y = b.top + box.clientTop;
        const dx = need(across, a.left, a.right, x, x + box.clientWidth), dy = need(way, a.top, a.bottom, y, y + box.clientHeight);
        if (dx) box.scrollLeft += dx;
        if (dy) box.scrollTop += dy;
      }
      const doc = inFrame(at), r = rect();
      if (!doc) {
        const by = need(way, r.top, r.bottom, 0, g.innerHeight);
        if (by) windowTo(g.scrollY + by);
        return;
      }
      const by = need(way, r.top, r.bottom, 0, N.docSize(doc[ID])[1]);
      if (by) frameTo(doc, N.docScroll(doc[ID]) + by);
      if (!outward) return;
      const frame = doc._frame, inner = rect;
      rect = () => { const o = outerPlace(frame), i = inner(); return new DOMRect(o[0] + i.left, o[1] + i.top, i.width, i.height); };
      at = frame;
    }
  }
  // Where the document in a frame begins, in the window of the document around it.
  const outerPlace = (frame) => { const r = frame.getBoundingClientRect(), s = (k) => parseFloat(N.computed(frame[ID], k)) || 0; return [r.left + frame.clientLeft + s('padding-left'), r.top + frame.clientTop + s('padding-top')]; };
  // What of a document in a frame can be seen, in its own window: no more than the documents around it show of it.
  function seenOf(doc, root) {
    if (doc === document) return root;
    const size = N.docSize(doc[ID]), frame = doc._frame, outer = seenOf(inFrame(frame) || document, root), [x, y] = outerPlace(frame), cut = N.seen(frame[ID], null);
    const all = { left: Math.max(0, outer.left - x), top: Math.max(0, outer.top - y), right: Math.min(size[0], outer.right - x), bottom: Math.min(size[1], outer.bottom - y) };
    if (cut) { const sx = goneX(frame) + x, sy = goneY(frame) + y; all.left = Math.max(all.left, cut[0] - sx); all.top = Math.max(all.top, cut[1] - sy); all.right = Math.min(all.right, cut[2] - sx); all.bottom = Math.min(all.bottom, cut[3] - sy); }
    return all;
  }
  function whenRead(doc, then) { if (doc._waiting) doc._waiting.push(then); else then(); }
  // ---------------------------------------------------------------- frames of other origins
  // The document in such a frame is a page of its own, with its own tree and scripts on its own thread
  // (apart.rs): nothing of it is here. Scripts on either side see of the other what any origin may see
  // of another: a window that can be sent a message, and sent elsewhere, and nothing more.
  const farEls = new Set();
  // The parts of the platform that have files of their own, once they are read.
  let shared = null;
  const denied = () => fail('SecurityError', 'Blocked a frame from accessing a cross-origin frame');
  // A window of another origin, seen from outside. `say` sends it a message and `go` sends it elsewhere;
  // `around` knows the windows that hold it, and `inner` those in it, each with its name.
  const SEEN = ['window', 'self', 'location', 'closed', 'frames', 'length', 'top', 'opener', 'parent', 'blur', 'close', 'focus', 'postMessage'];
  function outsideView(say, go, around, inner) {
    const place = new Proxy(Object.create(null), {
      get(t, k) { if (k === 'replace') return (u) => { go(String(u), true); }; return typeof k === 'symbol' || k === 'then' ? undefined : denied(); },
      set(t, k, v) { if (k !== 'href') denied(); go(String(v)); return true; },
      has() { return false; }, ownKeys() { return []; }, getOwnPropertyDescriptor() { return undefined; },
      defineProperty() { return denied(); }, deleteProperty() { return denied(); }, getPrototypeOf() { return null; }, setPrototypeOf() { return denied(); },
    });
    const own = {
      opener: null,
      postMessage(data, origin, moved) {
        if (!arguments.length) throw new TypeError('postMessage needs a message');
        if (typeof origin === 'object' && origin !== null) { moved = origin.transfer; origin = origin.targetOrigin; }
        say(data, farTarget(origin), moved);
      },
      focus() {}, blur() {}, close() {},
    };
    const isIndex = (k) => typeof k === 'string' && /^(0|[1-9]\d*)$/.test(k);
    const find = (k) => { const all = inner(); return isIndex(k) ? all[k] && all[k][1]() : typeof k === 'string' ? (all.find((f) => f[0] === k && k !== '') || [0, () => undefined])[1]() : undefined; };
    const read = (k) => {
      if (k === 'window' || k === 'self' || k === 'frames') return view;
      if (k === 'location') return place;
      if (k === 'parent') return around.parent();
      if (k === 'top') return around.top();
      if (k === 'closed') return around.closed();
      if (k === 'length') return inner().length;
      return own[k];
    };
    const quiet = (k) => k === 'then' || k === Symbol.toStringTag || k === Symbol.hasInstance || k === Symbol.isConcatSpreadable;
    const get = (k) => { if (SEEN.includes(k)) return read(k); const f = find(k); return f !== undefined ? f : quiet(k) ? undefined : denied(); };
    const view = new Proxy(Object.create(null), {
      get(t, k) { return get(k); },
      set(t, k, v) { if (k !== 'location') denied(); go(String(v)); return true; },
      has(t, k) { get(k); return true; },
      ownKeys() { return [...inner().map((f, i) => String(i)), ...SEEN, 'then', Symbol.toStringTag, Symbol.hasInstance, Symbol.isConcatSpreadable]; },
      getOwnPropertyDescriptor(t, k) {
        const value = get(k);
        if (k === 'location') return { get: undefined, set(v) { go(String(v)); }, enumerable: false, configurable: true };
        return { value, writable: false, enumerable: isIndex(k), configurable: true };
      },
      defineProperty() { return denied(); }, deleteProperty() { return denied(); }, getPrototypeOf() { return null; }, setPrototypeOf(t, p) { return p === null; }, preventExtensions() { return false; },
    });
    return view;
  }
  // The origin a message is meant for: any, the sender's own, or the one of an address.
  function farTarget(origin) {
    if (origin === '*') return '*';
    if (origin === undefined || origin === '/') return HOME;
    const p = N.urlParse(String(origin), null);
    if (p === null) fail('SyntaxError', 'Invalid target origin');
    return p[9];
  }
  // Is a message for that target one for the documents here?
  const forHome = (origin) => { const to = farTarget(origin); return to === '*' || origin === undefined || origin === '/' || (to === HOME && to !== 'null'); };
  // A message leaves as a copy: text, and the bytes of what it holds.
  function farSay(send, data, target, moved) {
    const p = shared.pack(data, moved === undefined || moved === null ? [] : Array.from(moved));
    send(target, ...p);
    if (p.after) p.after();
  }
  // May an <object> show a document from there? Not if it says, or its address does, that it holds a picture.
  const farFits = (el, to) => el.localName !== 'object' || (/^(text\/html|application\/(x-)?pdf)?$/i.test((el.getAttribute('type') || '').trim()) && !/\.(png|jpe?g|gif|webp|svg|bmp|ico|avif)([?#]|$)/i.test(to));
  // An <embed> is a frame when it holds a PDF: the viewer built in shows it.
  const pdfEmbed = (el) => /^application\/(x-)?pdf$/i.test((el.getAttribute('type') || '').trim()) || /\.pdf([?#]|$)/i.test(el.getAttribute('src') || '');
  const framed = (el) => { const tag = el.localName; return tag === 'iframe' || tag === 'object' || (tag === 'embed' && pdfEmbed(el)); };
  function farOpen(el, to) {
    if (farEls.has(el) || !shown(el) || !farFits(el, to) || !N.farOpen(el[ID], to)) return;
    farEls.add(el);
    N.framesNew();
    if (!el._trail) trailOf(el, to);
    // Those waiting for the page to be there; none once it is.
    def(el, '_farLoad', []);
  }
  // Send a frame somewhere, whatever it shows now: a new place to go back from, unless it is to `replace` the one before.
  function reframe(el, to, replace) { stepped(el, to, replace); unloadFrame(el); def(el, '_goto', to); loadFrame(el); }
  function farGo(el, to, by, replace) {
    if (boxed && !N.mayGo(el.ownerDocument[ID], true, by)) fail('SecurityError', 'This document is in a sandbox that keeps it from sending that frame elsewhere');
    sendFar(el, to, replace);
  }
  function sendFar(el, to, replace) {
    // Code is for the documents of one's own origin only.
    if (!farEls.has(el) || /^javascript:/i.test(to) || N.farPart(el[ID], to)) return;
    addTimer(() => { if (farEls.has(el)) reframe(el, to, replace); }, 0, [], false);
  }
  const farHref = (to) => { const p = N.urlParse(to, document.baseURI); if (p === null) fail('SyntaxError', 'Invalid URL'); return p[0]; };
  function farView(el) {
    if (!el._far) {
      const way = `0:${el[ID]}`;
      def(el, '_far', outsideView(
        (data, target, moved) => { if (farEls.has(el)) farSay((...a) => N.farSay(way, ...a), data, target, moved); },
        (to, replace) => farGo(el, farHref(to), undefined, replace),
        { parent: () => viewOf(el.ownerDocument) || g, top: () => g.top, closed: () => !farEls.has(el) }, () => (farEls.has(el) ? inWay(way) : [])));
    }
    return el._far;
  }
  // The windows further off than that, each by the way there from the page (`apart/ways.rs`).
  const ways = new Map();
  const inWay = (way) => {
    const got = N.farIn(way), out = [];
    for (let i = 0; i < got.length; i += 2) out.push([got[i + 1], () => viewAt(way + (way.endsWith(':') ? '' : ',') + got[i])]);
    return out;
  };
  function viewAt(way) {
    const [up, path] = way.split(':'), down = path ? path.split(',').map(Number) : [], n = +up;
    if (n === 0) {
      if (!down.length) return g;
      if (down.length === 1) { const el = wrap(down[0]); return farEls.has(el) ? farView(el) : el.contentWindow; }
    }
    const above = farAbove ? farAbove.origins.length : 0;
    if (n > above) return null;
    // What leads back to here, or to what is around here, is that.
    let j = 0;
    while (j < n && j < down.length && down[j] === farAbove.path[above - n + j]) j++;
    if (j) return viewAt(`${n - j}:${down.slice(j).join()}`);
    let view = ways.get(way);
    if (view) return view;
    const top = !down.length && n === above, last = down[down.length - 1], over = `${n}:${down.slice(0, -1).join()}`;
    view = outsideView(
      (data, target, moved) => farSay((...a) => N.farSay(way, ...a), data, target, moved),
      (to) => { if (n === 0 && boxed && !N.mayGo(wrap(down[0]).ownerDocument[ID], true)) fail('SecurityError', 'This document is in a sandbox that keeps it from sending that frame elsewhere'); farAway(farHref(to), way); },
      { parent: () => (down.length ? viewAt(over) : top ? view : viewAt(`${n + 1}:`)), top: () => g.top, closed: () => down.length > 0 && !N.farIn(over).includes(last) }, () => inWay(way));
    ways.set(way, view);
    return view;
  }
  // Take in one thing the pages in the frames have to tell; answers whether there was any.
  function farTake() {
    const got = N.farNews();
    if (got === null) return false;
    const el = wrap(got[1]), kind = got[0];
    if (kind === 'message') {
      let data, ports;
      try { [data, ports] = shared.unpack(got[2], got[3]); } catch (e) { return true; }
      const doc = frameDocs.get(got[1]);
      if (doc || el === document) dispatch(doc ? viewOf(doc) : g, new MessageEvent('message', { data, origin: got[4], source: viewAt(got[5]), ports }));
      return true;
    }
    if (kind === 'go') { if (farEls.has(el)) sendFar(el, got[2]); else if (el._cdoc) reframe(el, got[2]); return true; }
    if (!farEls.has(el)) return true;
    // It goes to where the page's own documents are, and may be one of them there.
    if (kind === 'home') { reframe(el, got[2], got[3]); return true; }
    if (kind === 'went') { stepped(el, got[2], got[3]); def(el, '_there', false); return true; }
    if (kind === 'walk') { if (farAbove) { if (!got[3] || onlyOf(el, got[2])) N.walkUp(got[2], got[3]); } else goBy(got[2], got[3] ? el : null); return true; }
    if (kind === 'step') {
      const t = trailOf(el), was = t.at, e = { url: got[2], state: got[3], far: true, group: t.list[was].group };
      if (got[4]) { t.list.splice(++t.at); t.list.push(e); addPlace(el, was, t.at); } else t.list[was] = e;
      return true;
    }
    if (kind === 'load') {
      const waiting = el._farLoad;
      def(el, '_there', true);
      def(el, '_farLoad', null);
      if (waiting && waiting.length) for (const f of waiting) { try { f(); } catch (e) { report(e); } } else dispatch(el, new Event('load'));
      return true;
    }
    return true;
  }
  // The page is itself in a frame of another origin: the windows around it, seen from here.
  const farAbove = (() => {
    const list = N.env('framed');
    if (!list) return null;
    return { origins: JSON.parse(list), path: N.env('path').split(',').map(Number), get parent() { return viewAt('1:'); }, get top() { return viewAt(`${this.origins.length}:`); } };
  })();
  // Send the page around this one elsewhere, or another window out there.
  function farAway(to, way, by) {
    if (!N.farAway(way, to, by)) console.error('Refused to send another window to ' + to + ': the frame is of another origin than what is around that, and the user has not just acted on it, or its sandbox does not allow it');
  }
  const wayUp = (top) => `${top ? farAbove.origins.length : 1}:`;
  g.__farMessage = function (text, buffers, origin, from) {
    if (!farAbove) return;
    let data, ports;
    try { [data, ports] = shared.unpack(text, buffers); } catch (e) { return; }
    dispatch(g, new MessageEvent('message', { data, origin, source: viewAt(from), ports }));
  };
  // An attribute changed: a frame whose address changes after it has loaded loads again.
  function attrChanged(el, attr) {
    const tag = N.name(el[ID]);
    if (attr === 'name' && (tag === 'iframe' || tag === 'object')) { N.framesNew(); return; }
    if (tag === 'img' && (attr === 'src' || attr === 'srcset')) { if (attr === 'src') def(el, '_img', undefined); imageChanged(el); return; }
    if (tag === 'canvas' && (attr === 'width' || attr === 'height')) { canvasResized(el); return; }
    if (tag === 'audio') { if (/^(src|autoplay|loop|controls)$/.test(attr)) mediaTouched(el, attr); return; }
    if (tag === 'script') { if (el._empty && shown(el)) prepare(el); return; }
    if (!(((attr === 'src' || attr === 'srcdoc') && tag === 'iframe') || (attr === 'data' && tag === 'object') || ((attr === 'src' || attr === 'type') && tag === 'embed' && (el._ran || pdfEmbed(el))))) return;
    if (el._cdoc === undefined && !el._ran) return;
    const to = el.hasAttribute('srcdoc') ? null : N.urlParse(el.getAttribute(attr) || 'about:blank', el.baseURI);
    stepped(el, to && to[0], to !== null && to[0] === trailOf(el).list[trailOf(el).at].url);
    unloadFrame(el);
    delete el._goto;
    if (shown(el)) loadFrame(el);
  }
  // `new Audio(address)` makes an element of this document.
  function audioFor(doc) { return function Audio(src) { if (!new.target) throw new TypeError("Audio must be called with 'new'"); const a = doc.createElement('audio'); a.setAttribute('preload', 'auto'); if (src !== undefined) a.setAttribute('src', `${src}`); return a; }; }
  // Is a node in the page, or in the page of a frame?
  function shown(node) {
    const r = N.top(node[ID]);
    return r === document[ID] || frameDocs.has(r);
  }
  // Read a frame's document to its end: its scripts run in its own world, in the order of the
  // markup, then those that wait for the end; then it is told that it is there.
  function runFrameScripts(doc) {
    if (!frameDocs.has(doc[ID])) return;
    const later = [], going = [], mute = barred(doc, 'scripts');
    const start = doc._waiting || [];
    def(doc, '_waiting', start);
    def(doc, 'readyState', 'loading');
    // A script may write more markup, or take some away.
    for (;;) {
      if (hushed(doc)) break;
      const id = (N.query(doc[ID], 'script', false) || []).find((id) => isScript(id) && !wrap(id)._ran);
      if (id === undefined) break;
      const el = wrap(id), src = scriptSrc(el), kind = lower(el.getAttribute('type') || '').trim();
      def(el, '_ran', true);
      if (mute) continue;
      if (kind === 'importmap') { try { N.importMap(el.textContent, el.baseURI, viewOf(doc)); } catch (e) { report(e); } continue; }
      const mod = kind === 'module';
      if (kind && !mod && !/javascript|ecmascript/.test(kind)) continue;
      if (!mod && el.hasAttribute('nomodule')) continue;
      let code = el.textContent, url = el.baseURI;
      if (cspOn) {
        const nonce = el.getAttribute('nonce');
        if (src === null ? !cspAsk('script-inline', code, nonce, false, el) : !cspAsk('script-url', N.resolve(src, id), nonce, false, el)) {
          if (src !== null) dispatch(el, new Event('error'));
          continue;
        }
      }
      if (src !== null) {
        const r = N.fetch(N.resolve(src, id), null, null, null, false, null, null, 'script', doc[ID]);
        if (r === null || r[0] >= 400) { dispatch(el, new Event('error')); continue; }
        code = r[2]; url = r[3];
      }
      const run = () => {
        if (mod) { const done = runModule(el, code, url); if (done) going.push(done); return; }
        runCode(el, code, url);
        if (src !== null) dispatch(el, new Event('load'));
      };
      if (mod || (src !== null && el.hasAttribute('defer') && !el.hasAttribute('async'))) later.push(run); else run();
    }
    const over = () => {
      const waiting = doc._waiting || [];
      def(doc, '_waiting', null);
      for (const f of waiting) f();
    };
    if (hushed(doc)) { if (doc.readyState !== 'complete') { def(doc, 'readyState', 'complete'); dispatch(doc, new Event('readystatechange')); } over(); return; }
    def(doc, 'readyState', 'interactive');
    dispatch(doc, new Event('readystatechange'));
    for (const run of later) run();
    const finish = () => {
      if (hushed(doc)) { over(); return; }
      dispatch(doc, new Event('DOMContentLoaded', { bubbles: true }));
      def(doc, 'readyState', 'complete');
      dispatch(doc, new Event('readystatechange'));
      for (const id of N.query(doc[ID], 'iframe, object, embed', false) || []) { const el = wrap(id); if (framed(el)) loadFrame(el); }
      for (const id of N.query(doc[ID], 'img', false) || []) imageChanged(wrap(id));
      for (const id of N.query(doc[ID], 'audio', false) || []) mediaTouched(wrap(id));
      const body = doc.body, src = body && body.getAttribute('onload');
      if (src) { const view = viewOf(doc); if (typeof view.onload !== 'function') try { view.onload = compile(body, src); } catch (e) { report(e); } }
      if (doc._view) { dispatch(doc._view, new Event('load')); dispatch(doc._view, new Event('pageshow')); }
      over();
      if (doc._url && doc._url.indexOf('#') > 0 && frameDocs.has(doc[ID])) frameFragment(doc, false);
    };
    if (going.length) Promise.all(going).then(finish, finish); else finish();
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
    if (shown(parent)) {
      // They run once all is in its place.
      const scripts = parent._empty ? [parent] : [];
      for (const m of moved) {
        if (N.type(m) !== 1) continue;
        const inner = N.shadowed() ? N.allUnder(m).filter((k) => /^(script|iframe|object|img|style|audio)$/.test(N.name(k))) : N.children(m).length ? N.query(m, 'script, iframe, object, img, style, audio', false) || [] : [];
        for (const s of [m].concat(inner)) {
          const el = wrap(s), tag = N.name(s);
          if (tag === 'script') scripts.push(el); else if (tag === 'iframe' || tag === 'object' || (tag === 'embed' && pdfEmbed(el))) loadFrame(el); else if (tag === 'img') imageChanged(el); else if (tag === 'audio') mediaTouched(el); else if (tag === 'source' && N.name(parent[ID]) === 'audio') mediaTouched(parent);
          // A style element says when its sheet, with all that it brings in, is there to be used.
          else if (tag === 'style' && N.ns(s) === null) addTimer(() => { if (el.isConnected) dispatch(el, new Event('load')); }, 0, [], false);
        }
      }
      // One may have taken the next out again.
      for (const el of scripts) if (el.isConnected) prepare(el);
    }
    return node;
  }
  function remove(node) {
    if (N.parent(node[ID]) === null) return;
    // It still belongs to the document it was in.
    if (docsMade) { const d = node.ownerDocument; if (node._doc !== (d === document ? undefined : d)) def(node, '_doc', d === document ? undefined : d); }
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
        case 7: return N.name(this[ID]);
        case 8: return '#comment';
        case 9: return '#document';
        case 10: return N.name(this[ID]);
        default: return '#document-fragment';
      }
    }
    get nodeValue() { const t = typeOf(this); return t === 3 || t === 7 || t === 8 ? N.data(this[ID]) : null; }
    set nodeValue(v) { const t = typeOf(this); if (t === 3 || t === 7 || t === 8) replaceData(this, 0, Infinity, v === null ? '' : String(v)); }
    get textContent() { const t = typeOf(this); return t === 9 || t === 10 ? null : t === 3 || t === 7 || t === 8 ? N.data(this[ID]) : N.text(this[ID]); }
    set textContent(v) {
      const t = typeOf(this);
      v = v === null || v === undefined ? '' : String(v);
      if (t === 3 || t === 7 || t === 8) { replaceData(this, 0, Infinity, v); return; }
      if (t !== 1 && t !== 11) return;
      for (const c of N.children(this[ID])) remove(wrap(c));
      // A new text node under an element needs none of the hierarchy checks.
      if (v !== '') { inserting(this, null, 1); N.insert(this[ID], N.create(3, v), null); ver++; if (this._empty && shown(this)) prepare(this); }
    }
    get parentNode() { return wrap(N.parent(this[ID])); }
    get parentElement() { const p = N.parent(this[ID]); return p !== null && N.type(p) === 1 ? wrap(p) : null; }
    get childNodes() {
      if (!this._childNodes) def(this, '_childNodes', live(() => N.children(this[ID]), NodeList.prototype, undefined, true));
      return this._childNodes;
    }
    get firstChild() { return wrap(N.end(this[ID], false, false)); }
    get lastChild() { return wrap(N.end(this[ID], true, false)); }
    get previousSibling() { return wrap(N.beside(this[ID], true, false)); }
    get nextSibling() { return wrap(N.beside(this[ID], false, false)); }
    get ownerDocument() {
      if (typeOf(this) === 9) return null;
      const r = N.top(this[ID]);
      return N.type(r) === 9 ? wrap(r) : wrap(r)._doc || document;
    }
    get isConnected() { return shown(this); }
    get baseURI() {
      const doc = typeOf(this) === 9 ? this : this.ownerDocument;
      // A document that no window shows goes by its own address, or by the first `<base>` in it.
      if (docsMade && doc !== document && !frameDocs.has(doc[ID])) {
        const base = N.byTagNs(doc[ID], HTML_NS, 'base').find((id) => N.getAttr(id, 'href') !== null), at = base === undefined ? null : N.urlParse(N.getAttr(base, 'href'), doc.URL);
        return at ? at[0] : doc.URL;
      }
      return N.resolve('', this[ID]);
    }
    getRootNode(o) { return wrap(o && o.composed ? N.top(this[ID]) : treeRoot(this[ID])); }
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
      const made = N.clone(this[ID], !!deep), id = Math.abs(made), of = this.ownerDocument;
      const c = wrap(id);
      if (docsMade && of && of !== document) def(c, '_doc', of);
      if (this instanceof Document) def(c, '_url', this.URL);
      if (this._indeterminate) def(c, '_indeterminate', true);
      // A script that has run has run in its copies too.
      if (made < 0) {
        if (this._ran && this.localName === 'script') def(c, '_ran', true);
        const from = N.byTag(this[ID], 'script');
        if (deep) N.byTag(id, 'script').forEach((s, i) => { if (wrap(from[i])._ran) def(wrap(s), '_ran', true); });
      }
      if (registries.size && shown(this)) for (const id of customIn(c[ID])) upgrade(wrap(id));
      return c;
    }
    contains(o) { return isNode(o) && ancestorOrSelf(this, o); }
    isSameNode(o) { return o === this; }
    isEqualNode(o) {
      if (!isNode(o) || typeOf(o) !== typeOf(this)) return false;
      const t = typeOf(this);
      if (t === 3 || t === 8) return this.nodeType === o.nodeType && N.data(this[ID]) === N.data(o[ID]);
      if (t === 7) return this.target === o.target && this.data === o.data;
      if (t === 10) return this.name === o.name && this.publicId === o.publicId && this.systemId === o.systemId;
      if (t === 1) {
        if (this.localName !== o.localName || this.namespaceURI !== o.namespaceURI || this.prefix !== o.prefix) return false;
        const a = N.attrNames(this[ID]), b = N.attrNames(o[ID]);
        if (a.length !== b.length) return false;
        for (const k of a) { const ns = N.attrNs(this[ID], k), other = ns === null ? k : N.findAttr(o[ID], ns, k.slice(k.indexOf(':') + 1)); if (other === null || N.attrNs(o[ID], other) !== ns || N.getAttr(this[ID], k) !== N.getAttr(o[ID], other)) return false; }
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
        if (t !== 3 || N.cdata(c)) continue;
        if (N.parent(c) === null) continue;
        const kids = N.children(this[ID]);
        let i = kids.indexOf(c) + 1, data = N.data(c);
        while (i < kids.length && N.type(kids[i]) === 3 && !N.cdata(kids[i])) { data += N.data(kids[i]); remove(wrap(kids[i])); i++; }
        if (data === '') remove(wrap(c)); else N.setData(c, data);
      }
      ver++;
    }
    lookupNamespaceURI(prefix) { const e = namer(this); return e === null ? null : N.nsOf(e[ID], prefix === null || prefix === undefined ? '' : String(prefix)); }
    lookupPrefix(ns) { const e = ns === null || ns === undefined || ns === '' ? null : namer(this); return e === null ? null : N.prefixOf(e[ID], String(ns)); }
    isDefaultNamespace(ns) { return this.lookupNamespaceURI(null) === (ns === undefined || ns === '' ? null : ns === null ? null : String(ns)); }
  }
  // The element whose names of namespaces hold for a node.
  const namer = (n) => { switch (n.nodeType) { case 1: return n; case 2: return n.ownerElement; case 9: return n.documentElement; case 10: case 11: return null; default: return n.parentElement; } };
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
    firstElementChild() { return wrap(N.end(this[ID], false, true)); },
    lastElementChild() { return wrap(N.end(this[ID], true, true)); },
    childElementCount() { return N.children(this[ID], true).length; },
  };
  const ParentMethods = {
    append(...items) { if (!items.length) return; insert(this, toFragment(items), null); },
    prepend(...items) { if (!items.length) return; insert(this, toFragment(items), this.firstChild); },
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
      return live(() => N.byTag(this[ID], name), HTMLCollection.prototype, byName, true);
    },
    getElementsByTagNameNS(ns, name) {
      ns = ns === null || ns === undefined ? '' : String(ns); name = String(name);
      return live(() => N.byTagNs(this[ID], ns, name), HTMLCollection.prototype, byName, true);
    },
    getElementsByClassName(names) {
      const list = String(names).split(/\s+/).filter(Boolean);
      // Plain class names go to the native selector matcher; unusual ones are compared here.
      const sel = list.every((n) => /^[A-Za-z_][\w-]*$/.test(n)) ? list.map((n) => '.' + n).join('') : null;
      return live(() => (!list.length ? [] : sel ? nodes(N.query(this[ID], sel, false) || [])
        : nodes(N.query(this[ID], '*', false)).filter((e) => { const c = (e.getAttribute('class') || '').split(/\s+/); return list.every((n) => c.includes(n)); })), HTMLCollection.prototype, byName);
    },
  };
  const ChildMethods = {
    remove() { remove(this); },
    before(...items) { const p = this.parentNode; if (p) insert(p, toFragment(items), this); },
    after(...items) { const p = this.parentNode; if (p) insert(p, toFragment(items), this.nextSibling); },
    replaceWith(...items) { const p = this.parentNode; if (p) { const next = this.nextSibling; remove(this); insert(p, toFragment(items), next); } },
  };
  const SiblingGetters = {
    previousElementSibling() { return wrap(N.beside(this[ID], true, true)); },
    nextElementSibling() { return wrap(N.beside(this[ID], false, true)); },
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
  // To the tree it is text; only its type and name differ.
  const asCData = () => { class CDATASection extends Text { get nodeType() { return 4; } get nodeName() { return '#cdata-section'; } } return CDATASection; };
  class Text extends CharacterData {
    constructor(data) { super(); return Object.setPrototypeOf(document.createTextNode(data === undefined ? '' : data), new.target.prototype); }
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
        stir();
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
  const CDATASection = asCData();
  class Comment extends CharacterData {
    constructor(data) { super(); return Object.setPrototypeOf(document.createComment(data === undefined ? '' : data), new.target.prototype); }
  }
  class ProcessingInstruction extends CharacterData {
    get target() { return N.name(this[ID]); }
    get sheet() { return N.sheetPi(this[ID]) === null ? null : sheetOf(this); }
  }
  class DocumentType extends Node {
    get name() { return this._name !== undefined ? this._name : N.name(this[ID]); }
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
  function assignedSlot(n) { const s = N.shadowed() ? N.slotOf(n[ID]) : null; return s !== null && N.shadow(N.host(treeRoot(s)))[1] ? wrap(s) : null; }
  class DocumentFragment extends Node {
    constructor() { super(); return Object.setPrototypeOf(document.createDocumentFragment(), new.target.prototype); }
    getElementById(id) { const n = N.byId(this[ID], String(id), false); return n === null ? null : wrap(n); }
  }
  mixin(DocumentFragment, ParentNode, ParentMethods);
  // Hit testing by geometry: the deepest boxes containing the point, innermost first.
  function boxesAt(tops, x, y) {
    const out = [];
    const visit = (el) => {
      const cs = computedStyle(el);
      if (cs.display === 'none') return;
      // What is in a drawing is found by the drawing, which knows the shapes and not only their boxes.
      const drawing = el.localName === 'svg' && el.namespaceURI === SVG_NS;
      if (!drawing) for (const c of el.children) visit(c);
      const r = el.getBoundingClientRect();
      if (x >= r.left && x < r.right && y >= r.top && y < r.bottom && cs.visibility === 'visible' && cs.pointerEvents !== 'none') {
        if (drawing) { const hit = N.svg(el[ID], 'hit', x + goneX(el), y + goneY(el)); for (let s = hit ? wrap(hit[0]) : null; s && s !== el; s = s.parentNode) out.push(s); }
        out.push(el);
      }
    };
    tops.forEach(visit);
    return out;
  }
  class ShadowRoot extends DocumentFragment {
    get host() { return wrap(N.host(this[ID])); }
    get mode() { return N.shadow(N.host(this[ID]))[1] ? 'open' : 'closed'; }
    get delegatesFocus() { return !!this._delegates; }
    get slotAssignment() { return 'named'; }
    get clonable() { return false; }
    get serializable() { return false; }
    get innerHTML() { return N.serialize(this[ID], false); }
    set innerHTML(html) { const f = wrap(markup(html === null ? '' : String(html), this.host)); for (const c of N.children(this[ID])) remove(wrap(c)); insert(this, f, null); }
    setHTMLUnsafe(html) { this.innerHTML = html; }
    getHTML() { return this.innerHTML; }
    get activeElement() {
      const el = activeIn(this.ownerDocument);
      if (!el) return null;
      const r = retarget(el, this);
      return treeRoot(r[ID]) === this[ID] ? r : null;
    }
    get styleSheets() {
      if (!this._sheets) def(this, '_sheets', live(() => nodes(N.query(this[ID], 'style, link[rel~=stylesheet]', false) || []).map(sheetOf), StyleSheetList.prototype));
      return this._sheets;
    }
    getSelection() { return this.ownerDocument.getSelection(); }
    elementsFromPoint(x, y) { return boxesAt(N.children(this[ID], true).map(wrap), x, y); }
    elementFromPoint(x, y) { const all = this.elementsFromPoint(x, y); return all.length ? all[0] : this.host; }
    getAnimations() { return []; }
  }
  const HOSTS = /^(article|aside|blockquote|body|div|footer|h[1-6]|header|main|nav|p|section|span)$/;
  // The slots whose contents changed hear of it once the script is done.
  const slotted = new Set();
  function slotChanged(id) {
    if (id === null) return;
    if (!slotted.size) Promise.resolve().then(() => { const all = [...slotted]; slotted.clear(); for (const s of all) dispatch(wrap(s), new Event('slotchange', { bubbles: true })); });
    slotted.add(id);
  }
  // The slot of a host that shows children of a given name.
  const slotNamed = (host, name) => { const sh = N.shadow(host); const s = sh && (N.query(sh[0], 'slot', false) || []).find((k) => (N.getAttr(k, 'name') || '') === name); return s === undefined ? null : s; };
  const slotName = (id) => { const t = N.type(id); return t === 1 ? N.getAttr(id, 'slot') || '' : t === 3 ? '' : null; };
  function slotsTouched(parent, added, removed) {
    if (N.shadow(parent) !== null) for (const id of added.concat(removed)) { const name = slotName(id); if (name !== null) slotChanged(slotNamed(parent, name)); }
    if (added.length && N.host(treeRoot(parent)) !== null) {
      for (const id of added) if (N.type(id) === 1) for (const s of [id].concat(N.query(id, 'slot', false) || [])) if (N.name(s) === 'slot' && N.assigned(s).length) slotChanged(s);
    }
  }
  // ---------------------------------------------------------------- Element
  class Attr extends Node {
    constructor(owner, name, ns, prefix, local) {
      super();
      def(this, '_owner', owner); def(this, '_name', name); def(this, '_value', '');
      def(this, '_space', ns || null); def(this, '_prefix', prefix || null); def(this, '_local', local === undefined ? name : local);
    }
    get name() { return this._name; }
    get localName() { return this._local; }
    get nodeName() { return this._name; }
    get nodeType() { return 2; }
    get specified() { return true; }
    get ownerElement() { return this._owner; }
    get ownerDocument() { return this._owner ? this._owner.ownerDocument : this._doc || document; }
    get namespaceURI() { return this._space; }
    get prefix() { return this._prefix; }
    get value() { return this._owner ? N.getAttr(this._owner[ID], this._name) || '' : this._value; }
    set value(v) { if (this._owner) { N.setAttr(this._owner[ID], this._name, String(v)); ver++; attrChanged(this._owner, this._name); } else this._value = String(v); }
    get nodeValue() { return this.value; }
    set nodeValue(v) { this.value = v === null ? '' : v; }
    get textContent() { return this.value; }
    set textContent(v) { this.value = v === null ? '' : v; }
    get parentNode() { return null; } get parentElement() { return null; } get previousSibling() { return null; } get nextSibling() { return null; }
    get firstChild() { return null; } get lastChild() { return null; } get childNodes() { return staticList([]); } get isConnected() { return false; }
    get baseURI() { return this.ownerDocument.baseURI; }
    hasChildNodes() { return false; }
    getRootNode() { return this; }
    normalize() {}
    contains(o) { return o === this; }
    appendChild(n) { if (!isNode(n)) throw new TypeError('not a Node'); fail('HierarchyRequestError'); }
    insertBefore(n) { return this.appendChild(n); }
    replaceChild(n) { return this.appendChild(n); }
    removeChild(n) { if (!isNode(n)) throw new TypeError('not a Node'); fail('NotFoundError'); }
    cloneNode() { const a = new Attr(null, this._name, this._space, this._prefix, this._local); a._value = this.value; const d = this.ownerDocument; if (d !== document) def(a, '_doc', d); return a; }
    isEqualNode(o) { return o instanceof Attr && o._space === this._space && o._local === this._local && o.value === this.value; }
    // Let go of its element, keeping what it says.
    _leave() { this._value = this.value; this._owner._attrs.delete(this._name); this._owner = null; }
  }
  const attrNode = (el, name) => {
    if (!el._attrs) def(el, '_attrs', new Map());
    let a = el._attrs.get(name);
    if (!a) { const ns = N.attrNs(el[ID], name), i = ns === null ? -1 : name.indexOf(':'); a = new Attr(el, name, ns, i < 0 ? null : name.slice(0, i), name.slice(i + 1)); el._attrs.set(name, a); }
    return a;
  };
  class NamedNodeMap {
    item(i) { const v = this[i >>> 0]; return v === undefined ? null : v; }
    getNamedItem(n) { return this._el.getAttributeNode(n); }
    getNamedItemNS(ns, n) { return this._el.getAttributeNodeNS(ns, n); }
    setNamedItemNS(a) { return this._el.setAttributeNodeNS(a); }
    removeNamedItemNS(ns, n) { const a = this._el.getAttributeNodeNS(ns, n); if (!a) fail('NotFoundError'); return this._el.removeAttributeNode(a); }
    setNamedItem(a) { return this._el.setAttributeNode(a); }
    removeNamedItem(n) { const a = this._el.getAttributeNode(n); if (!a) fail('NotFoundError'); return this._el.removeAttributeNode(a); }
    *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this[i]; }
  }
  const goodNames = new Map();
  const NAME_RE = /^[A-Za-z_:\u0080-\uffff][\w.:\u0080-\uffff-]*$/;
  // DOM, "valid element local name", "valid attribute local name" and "valid namespace prefix".
  const TAG_RE = /^(?:[A-Za-z][^\t\n\f\r \0\/>]*|[:_\u0080-\uffff][A-Za-z0-9\-.:_\u0080-\uffff]*)$/;
  const ATTR_RE = /^[^\t\n\f\r \0\/=>]+$/;
  const PREFIX_RE = /^[^\t\n\f\r \0\/>]+$/;
  const XML_NS = 'http://www.w3.org/XML/1998/namespace', XMLNS_NS = 'http://www.w3.org/2000/xmlns/';
  // The DOM Standard now takes names such as `di<v` for elements and `a:` for document types. Acid3 (tests 22, 23 and 25)
  // wants them refused, as they were before; the Web Platform Tests want them taken. False here follows the standard.
  const OLD_NAMES = true;
  function oldName(name, qualified) {
    if (!OLD_NAMES) return;
    if (!NAME_RE.test(name)) fail('InvalidCharacterError');
    if (qualified && /^:|:$|:.*:/.test(name)) fail('NamespaceError');
  }
  // DOM, "validate and extract": the namespace, prefix and local name in a qualified name.
  function split(ns, qname, attr) {
    ns = ns === null || ns === undefined || ns === '' ? null : String(ns);
    qname = String(qname);
    if (!attr) oldName(qname, true);
    const colon = qname.indexOf(':');
    const prefix = colon < 0 ? null : qname.slice(0, colon), local = qname.slice(colon + 1);
    if (prefix !== null && !PREFIX_RE.test(prefix)) fail('InvalidCharacterError');
    if (!(attr ? ATTR_RE : TAG_RE).test(local)) fail('InvalidCharacterError');
    if ((prefix !== null && ns === null) || (prefix === 'xml' && ns !== XML_NS) || ((qname === 'xmlns' || prefix === 'xmlns') !== (ns === XMLNS_NS))) fail('NamespaceError');
    return [ns, prefix, local];
  }
  // Markup set as text, read as what is in an element (or, without one, in a body): by the rules of the document it goes into.
  function markup(text, el) {
    if (el && inXml(el)) {
      const id = N.xmlPiece(text, el[ID]);
      if (typeof id === 'string') fail('SyntaxError', id);
      for (const s of N.byTag(id, '*')) if (N.name(s) === 'script') def(wrap(s), '_ran', true);
      return id;
    }
    return parseInert(text, el ? el.localName : 'body', el ? N.ns(el[ID]) : null);
  }
  function written(el, outer) {
    if (!inXml(el)) return N.serialize(el[ID], outer);
    const text = N.writeXml(el[ID], outer, true);
    return text === null ? fail('InvalidStateError', 'this cannot be written as XML') : text;
  }
  const camel = (s) => s.replace(/-([a-z])/g, (m, c) => c.toUpperCase());
  const kebab = (s) => (s === 'cssFloat' ? 'float' : s.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase()));
  // The declarations of a block as [property, value, priority], in the order written.
  function parseStyle(text) {
    const out = [];
    text = String(text || '');
    const declare = (k, v) => {
      k = k.trim(); v = v.trim();
      if (!k.startsWith('--')) k = lower(k);
      let pri = '';
      if (/!\s*important$/i.test(v)) { v = v.replace(/\s*!\s*important$/i, ''); pri = 'important'; }
      if (k && v) out.push([k, v, pri]);
    };
    if (!/["'\\]|\/\*|[(\[{][^)\]}]*[;:]/.test(text)) {
      for (const part of text.split(';')) { const i = part.indexOf(':'); if (i >= 0) declare(part.slice(0, i), part.slice(i + 1)); }
      return out;
    }
    // Strings, brackets and comments may hold ";" and ":" of their own. Comments around a name
    // or a value are no part of it; those inside a value stay.
    const n = text.length;
    let start = 0, colon = -1, from = -1, to = -1, depth = 0;
    const end = () => { if (colon >= 0 && from >= 0) declare(text.slice(start, colon).replace(/\/\*[^]*?\*\//g, ''), text.slice(from, to)); colon = from = to = -1; };
    for (let i = 0; i < n; i++) {
      const c = text[i], first = i;
      if (c === '/' && text[i + 1] === '*') { const e = text.indexOf('*/', i + 2); i = e < 0 ? n : e + 1; continue; }
      if (c === ' ' || c === '\t' || c === '\n' || c === '\r' || c === '\f') continue;
      if (c === '"' || c === "'") { for (i++; i < n && text[i] !== c; i++) if (text[i] === '\\') i++; }
      else if (c === '\\') i++;
      else if (c === '(' || c === '[' || c === '{') depth++;
      else if (c === ')' || c === ']' || c === '}') depth = Math.max(0, depth - 1);
      else if (c === ';' && depth === 0) { end(); start = i + 1; continue; }
      else if (c === ':' && depth === 0 && colon < 0) { colon = i; continue; }
      if (colon >= 0) { if (from < 0) from = first; to = Math.min(i, n - 1) + 1; }
    }
    end();
    return out;
  }
  // Only what the engine understands counts: other properties are not there, and other values are ignored.
  const knownProps = new Map();
  let goodValues = new Map();
  function known(k) {
    if (k.startsWith('--')) return true;
    let r = knownProps.get(k);
    if (r === undefined) { r = /^-?[a-z][a-z0-9-]*$/.test(k) && N.cssSupports('(' + k + ':inherit)'); knownProps.set(k, r); }
    return r;
  }
  function good(k, v) {
    if (k.startsWith('--')) return true;
    if (!known(k) || /[;{}]/.test(v.replace(/"[^"]*"|'[^']*'|url\([^)]*\)/g, ''))) return false;
    if (/\b(var|env)\(/i.test(v)) return true;
    const key = k + ':' + v;
    let r = goodValues.get(key);
    if (r === undefined) {
      if (goodValues.size > 5000) goodValues = new Map();
      r = N.cssSupports('(' + key + ')'); goodValues.set(key, r);
    }
    return r;
  }
  const styleOf = (el) => declarations(() => N.getAttr(el[ID], 'style') || '', (text) => { N.setAttr(el[ID], 'style', text); ver++; });
  // The longhands of a shorthand that can be taken apart, and what a value of it gives each of them.
  const partsOf = new Map();
  let expanded = new Map();
  function longhandsOf(k) {
    let r = partsOf.get(k);
    if (r === undefined) { const l = k.startsWith('--') ? null : N.cssExpand(k, 'inherit'); r = l ? l.filter((x, i) => i % 2 === 0) : null; partsOf.set(k, r); }
    return r;
  }
  // A value with var() in it is not known until it is used: its longhands have nothing to show.
  function expand(k, v) {
    if (/\b(var|env)\(/i.test(v)) return null;
    const key = k + ':' + v;
    let r = expanded.get(key);
    if (r === undefined) {
      if (expanded.size > 2000) expanded = new Map();
      const l = N.cssExpand(k, v);
      r = l ? new Map(l.filter((x, i) => i % 2 === 0).map((x, i) => [x, l[2 * i + 1]])) : null;
      expanded.set(key, r);
    }
    return r;
  }
  // Take out of a block all that says anything of the properties `k` covers: a shorthand that
  // covers more comes apart, and its other longhands stay. False if what is there is important and `pri` is not.
  function clear(d, k, pri) {
    const mine = longhandsOf(k) || [k];
    const hits = (e) => e[0] === k || mine.includes(e[0]) || (longhandsOf(e[0]) || []).some((x) => mine.includes(x));
    if (!pri && d.some((e) => e[2] && hits(e))) return false;
    for (let i = d.length - 1; i >= 0; i--) {
      const e = d[i];
      if (!hits(e)) continue;
      const theirs = e[0] === k ? null : longhandsOf(e[0]);
      const rest = theirs ? theirs.filter((x) => !mine.includes(x)) : [];
      const values = rest.length ? expand(e[0], e[1]) : null;
      d.splice(i, 1, ...rest.map((x) => [x, values ? values.get(x) : '', e[2]]));
    }
    return true;
  }
  // CSSOM, 6.6.1: a later declaration takes the place of what earlier ones said of the same properties.
  function settle(list) {
    const d = [];
    for (const e of list) {
      if (clear(d, e[0], e[2])) { d.push(e); continue; }
      // Held off by something important: a shorthand still sets the longhands that are free.
      const parts = longhandsOf(e[0]), values = parts && expand(e[0], e[1]);
      if (values) for (const k of parts) if (clear(d, k, e[2])) d.push([k, values.get(k), e[2]]);
    }
    return d;
  }
  // What a block says of one property: its own declaration, or its share of a shorthand's.
  function lookUp(d, k) {
    for (let i = d.length - 1; i >= 0; i--) {
      const e = d[i];
      if (e[0] === k) return e;
      const theirs = longhandsOf(e[0]);
      if (theirs && theirs.includes(k)) { const values = expand(e[0], e[1]); return [k, values ? values.get(k) : '', e[2]]; }
    }
    // A shorthand that was not written is told from its longhands, when all are there and agree on their weight.
    const parts = longhandsOf(k);
    if (!parts) return null;
    const each = parts.map((x) => lookUp(d, x));
    if (!each.every((e) => e && e[2] === each[0][2])) return null;
    const v = together(k, each.map((e) => e[1]));
    return v ? [k, v, each[0][2]] : null;
  }
  // The shortest value of a shorthand that gives its longhands these values (CSSOM, 6.7.2), or '' if none does.
  function together(k, v) {
    if (v.includes('')) return '';
    if (v.some((x) => /^(inherit|initial|unset|revert|revert-layer)$/.test(x))) return v.every((x) => x === v[0]) ? v[0] : '';
    if (k === 'flex') return v.join(' ');
    if (k === 'flex-flow') return v[1] === 'nowrap' ? v[0] : v[0] === 'row' ? v[1] : v.join(' ');
    if (k === 'gap') return v[0] === v[1] ? v[0] : v.join(' ');
    if (k.startsWith('grid')) return N.cssGrid(k, ...v) || '';
    const [t, r, b, l] = v;
    return l !== r ? v.join(' ') : b !== t ? [t, r, b].join(' ') : r !== t ? t + ' ' + r : t;
  }
  // The flexbox properties go by their old names too.
  const modern = (k) => (k.startsWith('-webkit-') || k.startsWith('webkit-') ? k.replace(/^-?webkit-(align-(content|items|self)|flex(-(basis|direction|flow|grow|shrink|wrap))?|justify-content|order|user-select)$/, '$1') : k);
  const propName = (k) => { k = String(k); return k.startsWith('--') ? k : modern(lower(k)); };
  const styleName = (k) => modern(kebab(k));
  // How a value is told back: a shorthand of flexbox, and whatever is of a grid, by what it stands for, not as it was written.
  const canonical = (k, v) => { if (k.startsWith('grid') && !/\b(var|env)\(/i.test(v)) return N.cssGrid(k, v) || v; const e = k === 'flex' || k === 'flex-flow' ? expand(k, v) : null; const out = e && together(k, longhandsOf(k).map((x) => e.get(x))); return out && good(k, out) ? out : v; };
  // A CSSStyleDeclaration over a block of declarations kept as text.
  function declarations(getText, setText) {
    const parsed = (text) => settle(parseStyle(text).filter((d) => { d[0] = modern(d[0]); if (!good(d[0], d[1])) return false; d[1] = canonical(d[0], d[1]); return true; }));
    const read = () => parsed(getText());
    const text = (d) => d.map((p) => p[0] + ': ' + p[1] + (p[2] ? ' !important' : '')).join('; ') + (d.length ? ';' : '');
    const write = (d) => setText(text(d.filter((p) => p[1] !== '')));
    const names = (d) => d.flatMap((p) => longhandsOf(p[0]) || [p[0]]);
    const api = {
      getPropertyValue(k) { const p = lookUp(read(), propName(k)); return p ? p[1] : ''; },
      getPropertyPriority(k) { const p = lookUp(read(), propName(k)); return p ? p[2] : ''; },
      setProperty(k, v, pri) {
        k = propName(k);
        v = v === null || v === undefined ? '' : String(v).trim();
        if (v !== '' && !good(k, v)) return;
        const d = read();
        clear(d, k, 'important');
        if (v !== '') d.push([k, canonical(k, v), pri ? 'important' : '']);
        write(d);
      },
      removeProperty(k) { k = propName(k); const d = read(); const p = lookUp(d, k); clear(d, k, 'important'); write(d); return p ? p[1] : ''; },
      item(i) { const l = names(read()); return i < l.length ? l[i] : ''; },
    };
    return new Proxy(api, {
      get(t, k) {
        if (typeof k !== 'string') return undefined;
        if (k in t) return t[k];
        if (k === 'cssText') return text(read());
        if (k === 'length') return names(read()).length;
        const i = index(k);
        if (i >= 0) return t.item(i);
        const name = styleName(k);
        return known(name) ? t.getPropertyValue(name) : undefined;
      },
      set(t, k, v) {
        if (k === 'cssText') write(parsed(v));
        else if (typeof k === 'string' && known(styleName(k))) t.setProperty(styleName(k), v);
        else t[k] = v;
        return true;
      },
      has(t, k) { return k in t || (typeof k === 'string' && (k === 'cssText' || k === 'length' || known(styleName(k)))); },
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
    get localName() { return N.name(this[ID]); }
    get prefix() { return prefixSeen ? N.prefix(this[ID]) : null; }
    get tagName() {
      let n = N.name(this[ID]);
      if (prefixSeen) { const p = N.prefix(this[ID]); if (p !== null) n = p + ':' + n; }
      return this._ns === undefined && !inXml(this) ? upper(n) : n;
    }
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
    _an(name) { return this._ns === undefined && !inXml(this) ? lower(name) : String(name); }
    getAttribute(name) { return N.getAttr(this[ID], this._an(name)); }
    getAttributeNS(ns, name) { const k = this._key(ns, name); return k === null ? null : N.getAttr(this[ID], k); }
    // The name that an attribute is kept under.
    _key(ns, name) { return N.findAttr(this[ID], ns === null || ns === undefined ? '' : String(ns), String(name)); }
    setAttribute(name, value) {
      name = String(name);
      if (!ATTR_RE.test(name)) fail('InvalidCharacterError');
      N.setAttr(this[ID], this._an(name), String(value)); ver++;
      attrChanged(this, this._an(name));
    }
    setAttributeNS(ns, name, value) {
      const [space, , local] = split(ns, name, true);
      const old = this._key(space, local), key = old === null ? String(name) : old;
      // Its namespace is known before anyone hears of it.
      if (old === null && space !== null) N.nameAttr(this[ID], key, space);
      N.setAttr(this[ID], key, String(value)); ver++;
      attrChanged(this, key);
    }
    hasAttribute(name) { return N.getAttr(this[ID], this._an(name)) !== null; }
    hasAttributeNS(ns, name) { return this._key(ns, name) !== null; }
    hasAttributes() { return N.attrNames(this[ID]).length > 0; }
    removeAttribute(name) {
      name = this._an(name);
      const a = this._attrs && this._attrs.get(name);
      if (a) a._leave();
      N.removeAttr(this[ID], name); ver++;
    }
    removeAttributeNS(ns, name) {
      const k = this._key(ns, name), a = this._attrs && this._attrs.get(k);
      if (k === null) return;
      if (a) a._leave();
      N.removeAttr(this[ID], k); ver++;
    }
    getAttributeNames() { return N.attrNames(this[ID]); }
    toggleAttribute(name, force) {
      const has = this.hasAttribute(name);
      const want = force === undefined ? !has : !!force;
      if (want && !has) this.setAttribute(name, ''); else if (!want && has) this.removeAttribute(name);
      return want;
    }
    getAttributeNode(name) { name = this._an(name); return N.getAttr(this[ID], name) === null ? null : attrNode(this, name); }
    getAttributeNodeNS(ns, name) { const k = this._key(ns, name); return k === null ? null : attrNode(this, k); }
    setAttributeNode(a) {
      if (!(a instanceof Attr)) throw new TypeError('not an Attr');
      if (a._owner && a._owner !== this) fail('InUseAttributeError');
      const old = this.getAttributeNodeNS(a._space, a._local);
      if (!a._owner) {
        const v = a._value;
        if (old) {
          old._leave();
          if (old._name !== a._name) { N.removeAttr(this[ID], old._name); }
        }
        a._owner = this;
        if (!this._attrs) def(this, '_attrs', new Map());
        this._attrs.set(a._name, a);
        N.nameAttr(this[ID], a._name, a._space);
        N.setAttr(this[ID], a._name, v); ver++;
        attrChanged(this, a._name);
      }
      return old;
    }
    setAttributeNodeNS(a) { return this.setAttributeNode(a); }
    removeAttributeNode(a) {
      if (!(a instanceof Attr) || a._owner !== this) fail('NotFoundError');
      a._leave();
      N.removeAttr(this[ID], a._name); ver++;
      return a;
    }
    get innerHTML() { return written(this, false); }
    set innerHTML(html) {
      const frag = wrap(markup(html === null ? '' : String(html), this));
      const into = this.localName === 'template' && N.ns(this[ID]) === null ? this.content : this;
      for (const c of N.children(into[ID])) remove(wrap(c));
      insert(into, frag, null);
    }
    attachShadow(init) {
      if (init === null || typeof init !== 'object' || !/^(open|closed)$/.test(init.mode)) throw new TypeError("attachShadow needs a mode of 'open' or 'closed'");
      const name = this.localName;
      if (N.ns(this[ID]) !== null || !(HOSTS.test(name) || name.includes('-')) || N.shadow(this[ID]) !== null) fail('NotSupportedError', 'no shadow root can be attached to this element');
      watching = true;
      const root = wrap(N.attachShadow(this[ID], init.mode === 'open'));
      if (init.delegatesFocus) def(root, '_delegates', true);
      ver++;
      return root;
    }
    get shadowRoot() { const s = N.shadow(this[ID]); return s !== null && s[1] ? wrap(s[0]) : null; }
    get assignedSlot() { return assignedSlot(this); }
    get outerHTML() { return written(this, true); }
    set outerHTML(html) {
      const p = this.parentNode;
      if (!p) return;
      if (p.nodeType === 9) fail('NoModificationAllowedError');
      const frag = wrap(markup(html === null ? '' : String(html), p.nodeType === 1 ? p : null)), next = this.nextSibling;
      remove(this);
      insert(p, frag, next);
    }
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
      if (!outside && !/^(afterbegin|beforeend)$/i.test(where)) fail('SyntaxError');
      const ctx = outside ? this.parentNode : this;
      if (ctx === null || ctx.nodeType === 9) fail('NoModificationAllowedError');
      const el = ctx.nodeType === 1 && !(N.ns(ctx[ID]) === null && ctx.localName === 'html' && !inXml(ctx)) ? ctx : null;
      this.insertAdjacentElement(where, wrap(markup(String(html), el)));
    }
    insertAdjacentText(where, text) { this.insertAdjacentElement(where, document.createTextNode(String(text))); }
    matches(sel) { const r = N.matches(this[ID], String(sel)); if (r === null) fail('SyntaxError', 'invalid selector: ' + sel); return r; }
    closest(sel) { for (let e = this; e; e = e.parentElement) if (e.matches(sel)) return e; return null; }
    get style() { if (!this._style) def(this, '_style', styleOf(this)); return this._style; }
    set style(v) { this.setAttribute('style', v); }
    get dataset() {
      const el = this;
      return new Proxy({}, {
        get(t, k) { const v = typeof k === 'string' ? N.getAttr(el[ID], 'data-' + kebab(k)) : null; return v === null ? t[k] : v; },
        set(t, k, v) { el.setAttribute('data-' + kebab(k), v); return true; },
        has(t, k) { return typeof k === 'string' && N.getAttr(el[ID], 'data-' + kebab(k)) !== null; },
        deleteProperty(t, k) { el.removeAttribute('data-' + kebab(k)); return true; },
        ownKeys() { return N.attrNames(el[ID]).filter((n) => n.startsWith('data-')).map((n) => camel(n.slice(5))); },
        getOwnPropertyDescriptor(t, k) { const v = N.getAttr(el[ID], 'data-' + kebab(k)); return v === null ? undefined : { value: v, writable: true, enumerable: true, configurable: true }; },
      });
    }
    click() {
      if (switchedOff(this)) return;
      ticking(this, () => dispatch(this, new MouseEvent('click', { bubbles: true, cancelable: true, view: g })));
    }
    focus(o) { if (focusable(this)) { moveFocus(this); if (inFrame(this) && !(o && o.preventScroll)) bringUp(this, 'nearest', 'nearest', true); } }
    blur() { if (document._active === this) moveFocus(null, this.ownerDocument); else if (focusDoc !== document && activeIn(this.ownerDocument) === this) moveFocus(null, this.ownerDocument); }
    scrollIntoView(o) { bringUp(this, (o && o.block) || (o === false ? 'end' : 'start'), (o && o.inline) || 'nearest', true); }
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
      } else if (kind === 'l') {
        // A length there may be a limit to: -1 while there is none.
        d.get = function () { const v = parseInt(N.getAttr(this[ID], attr), 10); return v >= 0 ? v : -1; };
        d.set = function (v) { v |= 0; if (v < 0) fail('IndexSizeError', "Failed to set the '" + prop + "' property: The value provided (" + v + ') is not positive or 0.'); N.setAttr(this[ID], attr, String(v)); ver++; };
      } else if (kind === 'u') {
        d.get = function () { const v = N.getAttr(this[ID], attr); return v === null ? '' : N.resolve(v, this[ID]); };
        d.set = function (v) { N.setAttr(this[ID], attr, String(v)); ver++; attrChanged(this, attr); };
      } else {
        d.get = function () { return N.getAttr(this[ID], attr) || ''; };
        d.set = function (v) { N.setAttr(this[ID], attr, String(v)); ver++; if (attr === 'srcdoc' || attr === 'name') attrChanged(this, attr); };
      }
      Object.defineProperty(cls.prototype, prop, d);
    }
  }
  class HTMLElement extends Element {
    constructor() { super(); return constructElement(new.target); }
    get hidden() { return this.hasAttribute('hidden'); }
    set hidden(v) { this.toggleAttribute('hidden', !!v); }
    get innerText() { return seenText(this); }
    set innerText(v) {
      const lines = String(v === null ? '' : v).split(/\r\n|\r|\n/);
      this.textContent = lines[0];
      for (const l of lines.slice(1)) { this.appendChild(this.ownerDocument.createElement('br')); if (l) this.appendChild(this.ownerDocument.createTextNode(l)); }
    }
    get tabIndex() { const v = parseInt(this.getAttribute('tabindex'), 10); return isNaN(v) ? (/^(a|button|input|select|textarea)$/.test(this.localName) ? 0 : -1) : v; }
    set tabIndex(v) { this.setAttribute('tabindex', v | 0); }
  }
  reflect(HTMLElement, { title: 's', lang: 's', dir: 's', accessKey: 's' });
  const TAGS = {
    slot: ['Slot', { name: 's' }], template: ['Template', { shadowRootMode: 's' }],
    a: ['Anchor', { href: 'u', target: 's', rel: 's', name: 's', type: 's', hreflang: 's', download: 's', ping: 's', referrerPolicy: 's' }],
    area: ['Area', { href: 'u', alt: 's', coords: 's', shape: 's', target: 's' }],
    audio: ['Audio', { src: 'u', autoplay: 'b', loop: 'b', controls: 'b', preload: 's', crossOrigin: 's' }], base: ['Base', { href: 'u', target: 's' }],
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
    iframe: ['IFrame', { src: 'u', srcdoc: 's', allow: 's', allowFullscreen: 'b', referrerPolicy: 's', loading: 's', name: 's', width: 's', height: 's', frameBorder: 's', scrolling: 's' }],
    img: ['Image', { srcset: 's', sizes: 's', loading: 's', decoding: 's', src: 'u', alt: 's', name: 's', width: 'i', height: 'i', useMap: 's', isMap: 'b', border: 's', align: 's', hspace: 'i', vspace: 'i', longDesc: 'u' }],
    input: ['Input', { name: 's', disabled: 'b', readOnly: 'b', required: 'b', multiple: 'b', webkitdirectory: 'b', placeholder: 's', src: 'u', alt: 's', accept: 's', maxLength: 'l', size: 'i', min: 's', max: 's', step: 's', pattern: 's', autofocus: 'b', defaultValue: 's:value', defaultChecked: 'b:checked',
      autocomplete: 's', dirName: 's', minLength: 'l', formAction: 'u', formEnctype: 's', formMethod: 's', formNoValidate: 'b', formTarget: 's' }],
    label: ['Label', { htmlFor: 's:for' }], legend: ['Legend', { align: 's' }], li: ['LI', { value: 'i', type: 's' }],
    link: ['Link', { href: 'u', rel: 's', media: 's', type: 's', hreflang: 's', charset: 's', rev: 's', target: 's', disabled: 'b' }],
    map: ['Map', { name: 's' }], meta: ['Meta', { name: 's', content: 's', httpEquiv: 's:http-equiv', scheme: 's' }],
    object: ['Object', { data: 'u', type: 's', name: 's', width: 's', height: 's', useMap: 's' }],
    ol: ['OList', { start: 'i', type: 's', reversed: 'b', compact: 'b' }], optgroup: ['OptGroup', { label: 's', disabled: 'b' }],
    option: ['Option', { disabled: 'b', label: 's', defaultSelected: 'b:selected' }],
    p: ['Paragraph', { align: 's' }], param: ['Param', { name: 's', value: 's' }], pre: ['Pre', { width: 'i' }],
    q: ['Quote', { cite: 'u' }], blockquote: ['Quote', { cite: 'u' }],
    script: ['Script', { src: 'u', integrity: 's', type: 's', charset: 's', defer: 'b', async: 'b', event: 's', htmlFor: 's:for' }],
    select: ['Select', { name: 's', disabled: 'b', multiple: 'b', size: 'i', required: 'b' }],
    source: ['Source', { src: 'u', type: 's', media: 's' }], span: ['Span', {}], style: ['Style', { media: 's', type: 's' }],
    table: ['Table', { border: 's', cellPadding: 's', cellSpacing: 's', width: 's', summary: 's', align: 's', bgColor: 's', frame: 's', rules: 's' }],
    tbody: ['TableSection', { align: 's', vAlign: 's' }], thead: ['TableSection', {}], tfoot: ['TableSection', {}],
    td: ['TableCell', { colSpan: 'i', rowSpan: 'i', headers: 's', abbr: 's', align: 's', vAlign: 's', width: 's', height: 's', noWrap: 'b', bgColor: 's', scope: 's', axis: 's' }],
    th: ['TableCell', {}], textarea: ['TextArea', { name: 's', disabled: 'b', readOnly: 'b', required: 'b', placeholder: 's', rows: 'i', cols: 'i', maxLength: 'l', minLength: 'l', wrap: 's', autocomplete: 's', dirName: 's', autofocus: 'b' }],
    title: ['Title', {}], tr: ['TableRow', { align: 's', vAlign: 's', bgColor: 's' }], ul: ['UList', { type: 's', compact: 'b' }],
    video: ['Video', { src: 'u', poster: 'u', width: 'i', height: 'i', autoplay: 'b', loop: 'b', controls: 'b', playsInline: 'b', preload: 's', crossOrigin: 's' }],
  };
  const PLAIN = 'abbr address article aside b bdi bdo cite code dfn em figcaption figure footer header hgroup i kbd main mark nav noscript rp rt ruby s samp section small strong sub summary sup u var wbr acronym big center tt strike nobr';
  const ifaces = {};
  const protoFor = {};
  class HTMLUnknownElement extends HTMLElement {}
  // What is behind media elements (media.js) is read when something is first asked of one.
  class HTMLMediaElement extends HTMLElement {}
  let mediaRead = false;
  const media = () => { if (!mediaRead) { mediaRead = true; N.mediaLoad()(g, shared); } };
  for (const k of 'error networkState readyState currentSrc paused ended seeking duration currentTime volume muted defaultMuted playbackRate defaultPlaybackRate preservesPitch buffered seekable played'.split(' ')) {
    Object.defineProperty(HTMLMediaElement.prototype, k, { get() { media(); return this[k]; }, set(v) { media(); this[k] = v; }, enumerable: true, configurable: true });
  }
  for (const k of 'canPlayType load play pause fastSeek'.split(' ')) Object.defineProperty(HTMLMediaElement.prototype, k, { value: function (...a) { media(); return this[k](...a); }, writable: true, enumerable: true, configurable: true });
  // One came into the page, or an attribute of it was changed.
  const mediaTouched = (el, attr) => { media(); shared.mediaTouched(el, attr); };
  Object.defineProperties(HTMLMediaElement, { HAVE_NOTHING: { value: 0 }, HAVE_METADATA: { value: 1 }, HAVE_CURRENT_DATA: { value: 2 }, HAVE_FUTURE_DATA: { value: 3 }, HAVE_ENOUGH_DATA: { value: 4 }, NETWORK_EMPTY: { value: 0 }, NETWORK_IDLE: { value: 1 }, NETWORK_LOADING: { value: 2 }, NETWORK_NO_SOURCE: { value: 3 } });
  g.HTMLMediaElement = HTMLMediaElement;
  for (const tag in TAGS) {
    const name = TAGS[tag][0];
    if (name === '') { protoFor[tag] = HTMLElement.prototype; continue; }
    const full = 'HTML' + name + 'Element';
    if (!ifaces[full]) {
      ifaces[full] = tag === 'audio' || tag === 'video' ? class extends HTMLMediaElement {} : class extends HTMLElement {};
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
  own('HTMLTemplateElement', { content() { return wrap(N.tpl(this[ID])); } });
  own('HTMLSlotElement', {}, {
    assignedNodes(o) {
      const given = N.assigned(this[ID]);
      if (!o || !o.flatten) return nodes(given);
      const out = [];
      const add = (id) => { if (N.type(id) === 1 && N.name(id) === 'slot' && N.host(treeRoot(id)) !== null) out.push(...wrap(id).assignedNodes(o)); else if (N.type(id) === 1 || N.type(id) === 3) out.push(wrap(id)); };
      for (const id of given.length || N.host(treeRoot(this[ID])) === null ? given : N.children(this[ID])) add(id);
      return out;
    },
    assignedElements(o) { return this.assignedNodes(o).filter((n) => typeOf(n) === 1); },
  });
  // Forms.
  const valueProp = {
    get() { return N.value(this[ID]); },
    set(v) {
      v = v === null ? '' : String(v);
      // The value of a control nobody types into is its attribute.
      if (/^(hidden|submit|image|reset|button|checkbox|radio)$/.test(this.type)) { this.setAttribute('value', v); return; }
      if (this.type === 'file') {
        if (v !== '') fail('InvalidStateError', "Failed to set the 'value' property on 'HTMLInputElement': This input element accepts a filename, which may only be programmatically set to the empty string.");
        N.setFiles(this[ID], '[]'); ver++; return;
      }
      const was = N.value(this[ID]);
      N.setValue(this[ID], v); ver++;
      // The caret goes to the end of another text.
      if (v !== was && (this.localName === 'textarea' || TEXT_TYPES.test(this.type))) { if (this._sel) def(this, '_sel', null); selections.field(this, false); }
    }, configurable: true, enumerable: true,
  };
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'value', valueProp);
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'checked', {
    get() { const c = N.checked(this[ID]); return c === null ? this.hasAttribute('checked') : c; },
    set(v) {
      N.setChecked(this[ID], !!v); ver++;
    }, configurable: true, enumerable: true,
  });
  // A control belongs to the form its `form` attribute names, else to the form it is inside.
  // The names of the custom elements that are controls of forms, as the end of a selector.
  let customControls = '';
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
      return N.selected(this[ID]);
    },
    set(v) {
      N.select(this[ID], !!v); ver++;
    }, configurable: true, enumerable: true,
  });
  own('HTMLSelectElement', {
    options() { if (!this._options) def(this, '_options', live(() => within(this, 'option'), HTMLCollection.prototype, byName)); return this._options; },
    length() { return within(this, 'option').length; },
    selectedOptions() { if (!this._chosen) def(this, '_chosen', live(() => within(this, 'option').filter((o) => o.selected), HTMLCollection.prototype, byName)); return this._chosen; },
    type() { return this.multiple ? 'select-multiple' : 'select-one'; },
  }, {
    add(o, before) { insert(this, o, typeof before === 'number' ? this.options[before] || null : before || null); },
    item(i) { return this.options[i] || null; },
    remove(i) { const o = arguments.length ? this.options[i] : this; if (o && o.parentNode) o.parentNode.removeChild(o); },
  });
  Object.defineProperty(ifaces.HTMLSelectElement.prototype, 'selectedIndex', {
    get() { return within(this, 'option').findIndex((o) => o.selected); },
    set(i) { within(this, 'option').forEach((o, at) => { N.select(o[ID], at === i); }); }, configurable: true, enumerable: true,
  });
  Object.defineProperty(ifaces.HTMLSelectElement.prototype, 'value', {
    get() { const o = within(this, 'option').find((o) => o.selected); return o ? o.value : ''; },
    set(v) { within(this, 'option').forEach((o) => { N.select(o[ID], o.value === String(v)); }); }, configurable: true, enumerable: true,
  });
  own('HTMLFormElement', {
    elements() { if (!this._elements) def(this, '_elements', live(() => within(this, 'input,button,select,textarea,fieldset,object' + customControls), HTMLCollection.prototype, byName)); return this._elements; },
    length() { return this.elements.length; },
  }, {
    submit() { sendForm(this, null); },
    requestSubmit(by) { submitForm(this, by || null); },
    reset() {
      if (!dispatch(this, new Event('reset', { bubbles: true, cancelable: true }))) return;
      for (const e of this.elements) { if (e._internals) call(e, 'formResetCallback', []); else N.resetValue(e[ID]); }
      for (const o of within(this, 'option')) N.resetValue(o[ID]);
      ver++;
    },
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
    own(c, { contentDocument() { return this.localName === 'iframe' && !this.isConnected ? null : frameDocument(this); }, contentWindow() { if (!this.isConnected && this.localName === 'iframe') return null; const d = frameDocument(this); return d ? viewOf(d) : farView(this); } },
      { getSVGDocument() { return frameDocument(this); } });
  }
  Object.defineProperty(ifaces.HTMLIFrameElement.prototype, 'sandbox', { get() { if (!this._box) def(this, '_box', new DOMTokenList(this, 'sandbox')); return this._box; }, set(v) { this.sandbox.value = v; }, configurable: true, enumerable: true });
  const INPUT_TYPES = 'hidden text search tel url email password date month week time datetime-local number range color checkbox radio file submit image reset button'.split(' ');
  const typeProp = (known, missing) => ({
    get() { const t = lower(N.getAttr(this[ID], 'type') || ''); return known.includes(t) ? t : missing; },
    set(v) {
      const was = this.type;
      this.setAttribute('type', v);
      // A field of text that was none before starts with the caret in front.
      if (known === INPUT_TYPES && !TEXT_TYPES.test(was) && TEXT_TYPES.test(this.type)) def(this, '_sel', [0, 0, 'none']);
    }, configurable: true, enumerable: true,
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
  const isRootBox = (el) => inFrame(el) ? el === el.ownerDocument.documentElement : el === document.documentElement || (el === document.body && N.env('quirks'));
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
  // Offsets do not count how far the boxes between are scrolled.
  function aroundOf(el, i) {
    const p = offsetParentOf(el), by = N.scrolled(el[ID], p ? p[ID] : null);
    return by && N.computed(el[ID], 'position') !== 'fixed' ? by[i] : 0;
  }
  // Scripts hear that a box was scrolled a moment later, once for however often it was.
  const partsDue = new Set();
  // An element was scrolled: set by those who watch where things are.
  let partMoved = () => {};
  function scrolledPart(el) {
    if (!partsDue.size) addTimer(() => {
      const due = [...partsDue];
      partsDue.clear();
      for (const type of ['scroll', 'scrollend']) for (const e of due) { const ev = new Event(type, { bubbles: e instanceof Document }); ev.isTrusted = true; dispatch(e, ev); }
      partMoved();
    }, 16, [], false);
    partsDue.add(el);
  }
  mixin(Element, {
    offsetParent() { return offsetParentOf(this); },
    offsetWidth() { const r = rectOf(this); return r ? Math.round(r[2] - r[0]) : 0; },
    offsetHeight() { const r = rectOf(this); return r ? Math.round(r[3] - r[1]) : 0; },
    offsetLeft() { const r = rectOf(this); if (!r) return 0; const pr = offsetOrigin(this); return Math.round(r[0] - (pr ? pr[4] : 0) + aroundOf(this, 0)); },
    offsetTop() { const r = rectOf(this); if (!r) return 0; const pr = offsetOrigin(this); return Math.round(r[1] - (pr ? pr[5] : 0) + aroundOf(this, 1)); },
    clientWidth() { if (isRootBox(this)) { const d = inFrame(this); return d ? Math.round(N.docSize(d[ID])[0]) : g.innerWidth; } const r = rectOf(this); return r ? Math.round(r[6] - r[4]) : 0; },
    clientHeight() { if (isRootBox(this)) { const d = inFrame(this); return d ? Math.round(N.docSize(d[ID])[1]) : g.innerHeight; } const r = rectOf(this); return r ? Math.round(r[7] - r[5]) : 0; },
    clientLeft() { const r = rectOf(this); return r ? Math.round(r[4] - r[0]) : 0; },
    clientTop() { const r = rectOf(this); return r ? Math.round(r[5] - r[1]) : 0; },
    scrollWidth() { if (isRootBox(this)) return this.clientWidth; const p = N.port(this[ID]); return p ? Math.round(p[2]) : 0; },
    scrollHeight() {
      if (!isRootBox(this)) { const p = N.port(this[ID]); return p ? Math.round(p[3]) : 0; }
      const d = inFrame(this);
      if (d) return Math.round(N.docSize(d[ID])[2]);
      const r = rectOf(document.documentElement);
      return Math.max(g.innerHeight, r ? Math.round(r[3]) : 0);
    },
  }, {
    getBoundingClientRect() { const r = rectOf(this); return r ? new DOMRect(r[0] - goneX(this), r[1] - goneY(this), r[2] - r[0], r[3] - r[1]) : new DOMRect(0, 0, 0, 0); },
    getClientRects() {
      const r = rectOf(this), all = r && N.rects(this[ID]);
      if (!all || all.length < 8) return r ? [this.getBoundingClientRect()] : [];
      const out = [], sx = goneX(this), sy = goneY(this);
      for (let i = 0; i < all.length; i += 4) out.push(new DOMRect(all[i] - sx, all[i + 1] - sy, all[i + 2] - all[i], all[i + 3] - all[i + 1]));
      return out;
    },
  });
  /** Scroll the window as far as it goes; the event follows when it has been drawn there. */
  const windowTo = (y) => { g.scrollY = g.pageYOffset = N.scrollTo(y); };
  for (const k of ['scrollTop', 'scrollLeft']) {
    Object.defineProperty(Element.prototype, k, {
      get() { if (isRootBox(this)) return k === 'scrollTop' ? goneY(this) : goneX(this); const p = N.port(this[ID]); return p ? p[k === 'scrollTop' ? 1 : 0] : 0; },
      set(v) {
        v = +v || 0;
        if (isRootBox(this)) { const d = inFrame(this); if (k === 'scrollTop') { if (d) frameTo(d, v); else windowTo(v); } return; }
        const p = N.port(this[ID]);
        if (p && N.scrollPart(this[ID], k === 'scrollTop' ? p[0] : v, k === 'scrollTop' ? v : p[1])) scrolledPart(this);
      }, configurable: true, enumerable: true,
    });
  }
  // ---------------------------------------------------------------- event handler properties
  // on<event> properties: a function set by script, else the element's on<event> attribute compiled on demand.
  const HANDLERS = 'abort auxclick blur cancel change click close contextmenu dblclick error focus input invalid keydown keypress keyup load mousedown mouseenter mouseleave mousemove mouseout mouseover mouseup reset resize scroll select submit toggle wheel'.split(' ');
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
          try { this._onFn[type] = compile(this, src); } catch (e) { report(e); this._onFn[type] = null; }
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
    get valid() { return N.validity(this._el[ID], true) <= 0; }
  }
  Object.defineProperty(ValidityState.prototype, 'valid', { enumerable: true });
  for (const k in FLAGS) Object.defineProperty(ValidityState.prototype, k, { get() { const f = N.validity(this._el[ID], true); return f > 0 && (f & FLAGS[k]) !== 0; }, configurable: true, enumerable: true });
  const validation = [{
    validity() { if (!this._validity) { const v = new ValidityState(); def(v, '_el', this); def(this, '_validity', v); } return this._validity; },
    willValidate() { return N.validity(this[ID]) >= 0; },
    validationMessage() { return N.fault(this[ID]); },
  }, {
    setCustomValidity(msg) { N.setCustom(this[ID], String(msg)); ver++; },
    checkValidity() { if (N.validity(this[ID]) <= 0) return true; dispatch(this, new Event('invalid', { cancelable: true })); return false; },
    reportValidity() { return sound([this], true); },
  }];
  for (const c of ['HTMLInputElement', 'HTMLButtonElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'HTMLFieldSetElement', 'HTMLOutputElement', 'HTMLObjectElement']) own(c, validation[0], validation[1]);
  const formControls = (root) => within(root, 'input,button,select,textarea,fieldset,object,output' + customControls);
  // Every control that is not as it should be hears of it; then the user does, at the first that left that to us.
  function sound(controls, tell) {
    let first = null, ok = true;
    for (const c of controls) if (unfit(c)) { ok = false; if (dispatch(c, new Event('invalid', { cancelable: true })) && !first) first = c; }
    if (tell && first) {
      const held = first._internals, at = (held && held._anchor) || first;
      first.focus();
      first.scrollIntoView({ block: 'nearest' });
      N.complain(at[ID], held ? held._message : first.validationMessage);
    }
    return ok;
  }
  const checkAll = (root) => { let ok = true; for (const e of formControls(root)) if (e._internals ? !e._internals.checkValidity() : typeof e.checkValidity === 'function' && !e.checkValidity()) ok = false; return ok; };
  own('HTMLFormElement', {}, { checkValidity() { return checkAll(this); }, reportValidity() { return sound(Array.from(this.elements), true); } });
  own('HTMLFieldSetElement', {
    type() { return 'fieldset'; },
    elements() { if (!this._elements) def(this, '_elements', live(() => formControls(this), HTMLCollection.prototype, byName)); return this._elements; },
  });
  // Labels: the label elements whose control is this one.
  const labelable = { labels() { if (!this._labels) def(this, '_labels', live(() => { const me = this; return nodes(N.query(0, 'label', false) || []).filter((l) => l.control === me); }, NodeList.prototype)); return this._labels; } };
  for (const c of ['HTMLInputElement', 'HTMLButtonElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'HTMLOutputElement', 'HTMLProgressElement', 'HTMLMeterElement']) own(c, labelable);
  // The types whose values are numbers too: of dates milliseconds since 1970, or months for type=month.
  const STEPS = { number: 1, range: 1, date: 1, month: 1, week: 1, time: 1, 'datetime-local': 1 };
  const toNumber = (type, v) => (STEPS[type] ? N.dateNumber(type, v) : NaN);
  const fromNumber = (type, n) => (type === 'number' || type === 'range' ? String(n) : N.dateText(type, n));
  const cannot = (el, what, why) => fail('InvalidStateError', "Failed to " + what + "' on 'HTMLInputElement': " + why);
  const TEXT_TYPES = /^(text|search|tel|url|password|email)$/;
  function step(el, n, sign) {
    const type = el.type, name = "execute 'step" + (sign > 0 ? 'Up' : 'Down');
    if (!STEPS[type]) cannot(el, name, 'This form element is not steppable.');
    const [size, base, min, max] = N.steps(el[ID]);
    if (!size) cannot(el, name, 'This form element does not have an allowed value step.');
    if (min > max) return;
    let v = toNumber(type, el.value);
    if (sign < 0 ? v < min : v > max) return;
    if (isNaN(v)) v = 0;
    // A value off the step grid first moves onto it, in the direction asked for.
    const off = (v - base) / size, onGrid = Math.abs(off - Math.round(off)) < 1e-9;
    n = n === undefined ? 1 : Math.trunc(n);
    if (!onGrid) { v = base + (sign > 0 ? Math.ceil(off) : Math.floor(off)) * size; n -= 1; }
    v += sign * n * size;
    if (v < min) v = base + Math.ceil((min - base) / size) * size;
    if (v > max) v = base + Math.floor((max - base) / size) * size;
    let text = fromNumber(type, +v.toPrecision(15));
    // Where steps are of less than a minute, seconds are written even if there are none.
    if (/time/.test(type) && text && size % 60000) { if (/(T|^)\d\d:\d\d$/.test(text)) text += ':00'; if (size % 1000 && !text.includes('.')) text += '.000'; }
    el.value = text;
  }
  const setSel = (el, s) => {
    const was = [el.selectionStart, el.selectionEnd];
    def(el, '_sel', s); N.setSelection(el[ID], s[0], s[1]);
    if (was[0] !== s[0] || was[1] !== s[1]) selections.field(el, s[0] !== s[1]);
  };
  const activeField = (doc) => { const el = document._active; return el && el.isConnected && el.ownerDocument === doc && (el.localName === 'textarea' || (el.localName === 'input' && TEXT_TYPES.test(el.type))) ? el : null; };
  // The files of inputs: each is made once, from what is told of it, and read when it is asked for.
  const given = new Map(), OURS = {};
  class FileList {
    constructor(key, files) { if (key !== OURS) throw new TypeError("Failed to construct 'FileList': Illegal constructor"); def(this, '_all', files); files.forEach((f, i) => { this[i] = f; }); }
    get length() { return this._all.length; }
    item(i) { return this._all[i >>> 0] || null; }
    [Symbol.iterator]() { return this._all[Symbol.iterator](); }
  }
  const late = (b, src) => {
    def(b, '_src', src);
    Object.defineProperty(b, '_bytes', { get() {
      const got = N.fileBytes(...this._src);
      if (got === null) fail('NotReadableError', 'The requested file could not be read, typically due to permission problems that have occurred after a reference to a file was acquired.');
      return new Uint8Array(got);
    }, configurable: true });
    return b;
  };
  const pickedFile = ([key, name, type, size, modified, relative]) => {
    let f = given.get(key);
    if (!f) {
      f = late(Object.create(File.prototype), [key, 0, size]);
      for (const [k, v] of [['_type', type], ['_name', name], ['_modified', modified], ['_relative', relative], ['_key', key]]) def(f, k, v);
      given.set(key, f);
    }
    return f;
  };
  const keyOf = (f) => {
    if (f._key === undefined) { const b = f._bytes; def(f, '_key', N.keepFile(f.name, f.type, f.lastModified, b.buffer, b.byteOffset, b.length)); given.set(f._key, f); }
    return f._key;
  };
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'files', {
    get() {
      if (this.type !== 'file') return null;
      const told = N.files(this[ID]);
      if (this._told !== told) { def(this, '_told', told); def(this, '_files', new FileList(OURS, JSON.parse(told).map(pickedFile))); }
      return this._files;
    },
    set(l) {
      if (l === null || l === undefined) return;
      if (!(l instanceof FileList)) throw new TypeError("Failed to set the 'files' property on 'HTMLInputElement': Failed to convert value to 'FileList'.");
      if (this.type === 'file') { N.setFiles(this[ID], JSON.stringify(Array.from(l, keyOf))); def(this, '_told', N.files(this[ID])); def(this, '_files', l); ver++; }
    }, configurable: true, enumerable: true,
  });
  selections.list = (files) => new FileList(OURS, files);
  // A script opens what an input has to choose from: only for the user, who has just done something.
  function showPicker(el, fixed) {
    const cls = el.constructor.name === 'HTMLSelectElement' ? 'HTMLSelectElement' : 'HTMLInputElement', why = "Failed to execute 'showPicker' on '" + cls + "': " + cls + '::showPicker() ';
    if (fixed) fail('InvalidStateError', why + 'cannot be used on immutable controls.');
    if (farAbove && !/^(file|color)$/.test(el.type)) fail('SecurityError', why + 'called from cross-origin iframe.');
    if (!N.openPicker(el[ID])) fail('NotAllowedError', why + 'requires user activation.');
  }
  own('HTMLSelectElement', {}, { showPicker() { showPicker(this, this.matches(':disabled')); } });
  own('HTMLInputElement', {
    list() { if (/^(hidden|password|checkbox|radio|file|submit|image|reset|button)$/.test(this.type)) return null; const id = N.getAttr(this[ID], 'list'); const el = id === null ? null : document.getElementById(id); return el && el.localName === 'datalist' ? el : null; },
  }, {
    showPicker() { showPicker(this, this.matches(':disabled') || (this.hasAttribute('readonly') && (TEXT_TYPES.test(this.type) || this.type === 'number' || (STEPS[this.type] && this.type !== 'range')))); },
    stepUp(n) { step(this, n, 1); },
    stepDown(n) { step(this, n, -1); },
    select() { if (this.localName === 'textarea' || TEXT_TYPES.test(this.type)) { this.focus(); setSel(this, [0, this.value.length, 'none']); } },
    setSelectionRange(start, end, dir) {
      if (!TEXT_TYPES.test(this.type)) fail('InvalidStateError');
      const len = this.value.length;
      end = Math.min(end >>> 0, len); start = Math.min(start >>> 0, end);
      setSel(this, [start, end, dir === 'forward' || dir === 'backward' ? dir : 'none']);
    },
  });
  const selection = (i) => ({
    get() { if (this.localName === 'input' && !TEXT_TYPES.test(this.type)) return null; const now = i < 2 ? N.selection(this[ID]) : null; if (now) return now[i]; const len = this.value.length; return this._sel ? (i === 2 ? this._sel[2] : Math.min(this._sel[i], len)) : (i === 2 ? 'none' : len); },
    set(v) {
      if (this.localName === 'input' && !TEXT_TYPES.test(this.type)) fail('InvalidStateError');
      const now = N.selection(this[ID]), len = this.value.length, s = now ? [now[0], now[1], 'none'] : this._sel ? this._sel.slice() : [len, len, 'none'];
      s[i] = i === 2 ? (v === 'forward' || v === 'backward' ? v : 'none') : Math.min(v >>> 0, len);
      if (s[0] > s[1]) s[i === 0 ? 1 : 0] = s[i];
      setSel(this, s);
    }, configurable: true, enumerable: true,
  });
  for (const c of ['HTMLInputElement', 'HTMLTextAreaElement']) {
    ['selectionStart', 'selectionEnd', 'selectionDirection'].forEach((k, i) => Object.defineProperty(ifaces[c].prototype, k, selection(i)));
  }
  def(ifaces.HTMLTextAreaElement.prototype, 'select', ifaces.HTMLInputElement.prototype.select);
  def(ifaces.HTMLTextAreaElement.prototype, 'setSelectionRange', function (start, end, dir) {
    const len = this.value.length; end = Math.min(end >>> 0, len); start = Math.min(start >>> 0, end);
    setSel(this, [start, end, dir === 'forward' || dir === 'backward' ? dir : 'none']);
  });
  for (const c of ['HTMLInputElement', 'HTMLTextAreaElement']) {
    def(ifaces[c].prototype, 'setRangeText', function setRangeText(text, start, end, mode = 'preserve') {
      if (!arguments.length) throw new TypeError("Failed to execute 'setRangeText': 1 argument required, but only 0 present.");
      if (this.localName === 'input' && !TEXT_TYPES.test(this.type)) fail('InvalidStateError');
      if (!/^(select|start|end|preserve)$/.test(mode)) throw new TypeError(`The provided value '${mode}' is not a valid enum value of type SelectionMode.`);
      text = String(text);
      let a = this.selectionStart, z = this.selectionEnd;
      if (arguments.length === 1) { start = a; end = z; } else { start >>>= 0; end >>>= 0; }
      if (start > end) fail('IndexSizeError');
      const was = this.value;
      start = Math.min(start, was.length); end = Math.min(end, was.length);
      N.setValue(this[ID], was.slice(0, start) + text + was.slice(end)); ver++;
      const stop = start + text.length, more = text.length - (end - start);
      if (mode === 'select') { a = start; z = stop; } else if (mode === 'start') a = z = start; else if (mode === 'end') a = z = stop;
      else { a = a > end ? a + more : a > start ? start : a; z = z > end ? z + more : z > start ? stop : z; }
      def(this, '_sel', [a, z, 'none']); N.setSelection(this[ID], a, z);
      selections.field(this, false);
    });
  }
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'valueAsNumber', {
    get() { return toNumber(this.type, this.value); },
    set(n) {
      n = +n;
      if (Math.abs(n) === Infinity) throw new TypeError("Failed to set the 'valueAsNumber' property on 'HTMLInputElement': The value provided is infinite.");
      if (!STEPS[this.type]) fail('InvalidStateError', "Failed to set the 'valueAsNumber' property on 'HTMLInputElement': This input element does not support Number values.");
      this.value = isNaN(n) ? '' : fromNumber(this.type, n);
    }, configurable: true, enumerable: true,
  });
  Object.defineProperty(ifaces.HTMLInputElement.prototype, 'valueAsDate', {
    get() {
      const type = this.type;
      if (!/^(date|month|week|time)$/.test(type)) return null;
      const n = type === 'month' ? toNumber('date', this.value + '-01') : toNumber(type, this.value);
      return isNaN(n) ? null : new Date(n);
    },
    set(d) {
      const type = this.type;
      const why = "Failed to set the 'valueAsDate' property on 'HTMLInputElement': ";
      if (d !== null && !(d instanceof Date)) throw new TypeError(why + 'The provided value is not a Date.');
      if (!/^(date|month|week|time)$/.test(type)) fail('InvalidStateError', why + 'This input element does not support Date values.');
      if (d === null || isNaN(d)) { this.value = ''; return; }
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
  Object.defineProperty(ifaces.HTMLScriptElement.prototype, 'async', { configurable: true, enumerable: true, get() { return this.hasAttribute('async'); }, set(v) { this.toggleAttribute('async', !!v); def(this, '_inOrder', !v); } });
  own('HTMLImageElement', { complete() { return N.image(this[ID])[0] !== 1 && !awaited.has(this); }, naturalWidth() { return N.image(this[ID])[1]; }, naturalHeight() { return N.image(this[ID])[2]; }, currentSrc() { return N.image(this[ID])[3]; } });
  def(ifaces.HTMLImageElement.prototype, 'decode', function () {
    const id = this[ID];
    return new Promise((ok, no) => {
      const look = () => { const st = N.image(id)[0]; if (st === 2) ok(); else if (st === 1) addTimer(look, 10, [], false); else no(new DOMException('The image cannot be decoded', 'EncodingError')); };
      look();
    });
  });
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
    // What is open at the end is closed there.
    if (quote) cur += quote;
    if (depth > 0) { cur += '}'.repeat(depth); push(); } else if (cur.trim()[0] === '@') { cur += ';'; push(); }
    return out;
  }
  class CSSRule {
    constructor(sheet, text) { def(this, 'parentStyleSheet', sheet); def(this, '_text', text); }
    get type() {
      const t = this._text;
      return t[0] !== '@' ? 1 : /^@charset/i.test(t) ? 2 : /^@import/i.test(t) ? 3 : /^@media/i.test(t) ? 4 : /^@font-face/i.test(t) ? 5 : /^@page/i.test(t) ? 6 : /^@namespace/i.test(t) ? 10 : 0;
    }
    get cssText() { return this._text; }
    get namespaceURI() { const m = this.type === 10 && /(?:url\(\s*)?(?:"([^"]*)"|'([^']*)'|([^\s"')]+))\s*\)?\s*;?\s*$/i.exec(this._text); return m ? m[1] || m[2] || m[3] || '' : undefined; }
    get prefix() { if (this.type !== 10) return undefined; const m = /^@namespace\s+([^\s"'(]+)\s+/i.exec(this._text); return m ? m[1] : ''; }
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
  Object.assign(CSSRule, { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6, NAMESPACE_RULE: 10 });
  Object.assign(CSSRule.prototype, { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6, NAMESPACE_RULE: 10 });
  class CSSRuleList { item(i) { const v = this[i >>> 0]; return v === undefined ? null : v; } *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this[i]; } }
  class StyleSheetList { item(i) { const v = this[i >>> 0]; return v === undefined ? null : v; } *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this[i]; } }
  class StyleSheet {}
  // The sheet of a <style> or <link rel=stylesheet> element. Its rules follow the element's text
  // until insertRule or deleteRule changes them; the style engine then uses the changed rules.
  // Is the sheet of a node somewhere else? And what the node says of it: an element in attributes, an `<?xml-stylesheet?>` in its data.
  const linked = (o) => !!o && (o.localName === 'link' || o instanceof ProcessingInstruction);
  const sheetSays = (o, k) => { if (!(o instanceof ProcessingInstruction)) return o.getAttribute(k); const v = N.sheetPi(o[ID]); return v === null ? null : v[{ href: 0, media: 1, title: 2 }[k]] || null; };
  class CSSStyleSheet extends StyleSheet {
    constructor(owner) {
      super();
      def(this, 'ownerNode', isNode(owner) ? owner : null);
      if (this.ownerNode) return;
      // Made by a script, for documents and shadow roots to adopt.
      def(this, '_css', ''); def(this, '_users', new Set()); def(this, '_off', !!(owner && owner.disabled));
      def(this, '_media', owner && owner.media ? String(owner.media.mediaText === undefined ? owner.media : owner.media.mediaText) : '');
    }
    replaceSync(text) {
      if (this.ownerNode) fail('NotAllowedError');
      this._css = splitRules(String(text)).filter((r) => !/^@import/i.test(r)).join('\n');
      this._key = undefined;
      this._tell();
    }
    replace(text) { try { this.replaceSync(text); return Promise.resolve(this); } catch (e) { return Promise.reject(e); } }
    _tell() { ver++; for (const root of this._users) adoptAll(root); }
    _text() { return this._off ? '' : this._media ? '@media ' + this._media + ' {' + this._css + '}' : this._css; }
    get type() { return 'text/css'; }
    get href() { const o = this.ownerNode; return !linked(o) ? null : o.localName === 'link' ? o.href : N.resolve(sheetSays(o, 'href') || '', o[ID]); }
    get title() { return this.ownerNode ? sheetSays(this.ownerNode, 'title') : null; }
    get media() { const me = this, o = this.ownerNode || { getAttribute() { return me._media; } }; return { get mediaText() { return sheetSays(o, 'media') || ''; }, get length() { return (sheetSays(o, 'media') || '').split(',').filter((m) => m.trim()).length; } }; }
    get disabled() { return !!this._off; }
    set disabled(v) { if (!this.ownerNode) { this._off = !!v; this._tell(); } }
    get parentStyleSheet() { return null; }
    get ownerRule() { return null; }
    _source() {
      const o = this.ownerNode;
      if (!o) return this._css;
      if (!linked(o)) return o.textContent;
      const href = sheetSays(o, 'href') || '';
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
    _commit() {
      if (!this.ownerNode) { this._css = this._key = this._list().map((r) => r._text).join('\n'); this._tell(); return; }
      N.setSheet(this.ownerNode[ID], this._list().map((r) => r._text).join('\n')); ver++;
    }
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
  function adoptAll(root) { N.adopt(root[ID], ...(root._adopted || []).map((s) => s._text())); }
  const adopting = {
    get() {
      if (!this._adoptedList) {
        const root = this;
        def(this, '_adopted', []);
        // Changes to the list itself count too: `adoptedStyleSheets.push(sheet)`.
        def(this, '_adoptedList', new Proxy(this._adopted, {
          set(t, k, v) {
            if (typeof k === 'string' && /^\d+$/.test(k)) { checkSheet(v); v._users.add(root); }
            t[k] = v;
            if (k !== 'length' || t.every((s) => s)) { ver++; adoptAll(root); }
            return true;
          },
          deleteProperty(t, k) { delete t[k]; return true; },
        }));
      }
      return this._adoptedList;
    },
    set(v) {
      const list = Array.from(v);
      list.forEach(checkSheet);
      this.adoptedStyleSheets;
      for (const s of this._adopted) if (s) s._users.delete(this);
      this._adopted.splice(0, this._adopted.length, ...list);
      for (const s of list) s._users.add(this);
      ver++;
      adoptAll(this);
    }, configurable: true, enumerable: true,
  };
  function checkSheet(s) { if (!(s instanceof CSSStyleSheet)) throw new TypeError('not a CSSStyleSheet'); if (s.ownerNode) fail('NotAllowedError', 'only constructed style sheets can be adopted'); }
  Object.defineProperty(ShadowRoot.prototype, 'adoptedStyleSheets', adopting);
  const sheetOf = (el) => { if (!el._sheet) def(el, '_sheet', new CSSStyleSheet(el)); return el._sheet; };
  own('HTMLStyleElement', { sheet() { return sheetOf(this); } });
  own('HTMLLinkElement', { sheet() { return /(^|\s)stylesheet(\s|$)/i.test(this.getAttribute('rel') || '') ? sheetOf(this) : null; } });
  // ---------------------------------------------------------------- SVG
  // The SVG interfaces: structure and attribute values here, and what the drawing itself knows
  // (boxes, matrices, lengths of paths, places of letters) asked of it through N.svg.
  const svgAsk = (el, what, a, b) => N.svg(el[ID], what, a === undefined ? 0 : +a, b === undefined ? 0 : +b);
  const constants = (cls, names, from) => names.split(' ').forEach((k, i) => { for (const o of [cls, cls.prototype]) Object.defineProperty(o, k, { value: i + (from || 0), enumerable: true }); });
  const SVG_UNITS = ['', '', '%', 'em', 'ex', 'px', 'cm', 'mm', 'in', 'pt', 'pc'];
  const SVG_PX = { '': 1, px: 1, cm: 96 / 2.54, mm: 96 / 25.4, in: 96, pt: 96 / 72, pc: 16 };
  // A length is that of an attribute, or one in a list, or stands by itself.
  class SVGLength {
    constructor(el, attr, or, text) { def(this, '_el', el); def(this, '_attr', attr); def(this, '_or', or || '0'); def(this, '_own', text || '0'); def(this, '_list', null); }
    _get() { const v = this._attr ? N.getAttr(this._el[ID], this._attr) : this._own; return v === null ? this._or : v; }
    _put(s) { if (this._attr) { this._el.setAttribute(this._attr, s); return; } this._own = s; if (this._list) this._list._write(); }
    _text() { return this._own; }
    _copy() { return new SVGLength(this._el, null, '0', this.valueAsString); }
    _parts() {
      const m = /^\s*([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)\s*(%|em|ex|px|cm|mm|in|pt|pc)?\s*$/i.exec(this._get() || '0');
      return m ? [parseFloat(m[1]), lower(m[2] || '')] : [0, ''];
    }
    // How many pixels one of a unit is. What a percentage is of, and how large the letters are, only the drawing knows.
    _px(u) {
      if (u in SVG_PX) return SVG_PX[u];
      const v = this._el ? svgAsk(this._el, 'view') : null;
      if (u !== '%') return (v ? v[2] : 16) * (u === 'ex' ? 0.5 : 1);
      if (!v) fail('NotSupportedError');
      const a = this._attr || this._axis || '';
      return (/^(r|fr)$/.test(a) ? Math.sqrt((v[0] * v[0] + v[1] * v[1]) / 2) : /y|height$/i.test(a) ? v[1] : v[0]) / 100;
    }
    get unitType() { const u = this._parts()[1]; return u === '' ? 1 : SVG_UNITS.indexOf(u); }
    get valueInSpecifiedUnits() { return this._parts()[0]; }
    set valueInSpecifiedUnits(v) { this._put(String(+v) + this._parts()[1]); }
    get valueAsString() { const p = this._parts(); return p[0] + p[1]; }
    set valueAsString(v) { this._put(String(v)); }
    get value() { const p = this._parts(); return p[0] * this._px(p[1]); }
    set value(v) { const u = this._parts()[1]; this._put(String(+v / this._px(u)) + u); }
    newValueSpecifiedUnits(type, v) { if (!(type >= 1 && type <= 10)) fail('NotSupportedError'); this._put(String(+v) + SVG_UNITS[type]); }
    convertToSpecifiedUnits(type) { if (!(type >= 1 && type <= 10)) fail('NotSupportedError'); const u = SVG_UNITS[type]; this._put(String(this.value / this._px(u)) + u); }
  }
  constants(SVGLength, 'SVG_LENGTHTYPE_UNKNOWN SVG_LENGTHTYPE_NUMBER SVG_LENGTHTYPE_PERCENTAGE SVG_LENGTHTYPE_EMS SVG_LENGTHTYPE_EXS SVG_LENGTHTYPE_PX SVG_LENGTHTYPE_CM SVG_LENGTHTYPE_MM SVG_LENGTHTYPE_IN SVG_LENGTHTYPE_PT SVG_LENGTHTYPE_PC');
  class SVGNumber {
    constructor(v) { def(this, '_v', +v || 0); def(this, '_list', null); }
    get value() { return this._v; }
    set value(v) { this._v = +v; if (this._list) this._list._write(); }
    _text() { return String(this._v); }
    _copy() { return new SVGNumber(this._v); }
  }
  class SVGAngle {
    constructor(el, attr) { def(this, '_el', el || null); def(this, '_attr', attr); def(this, '_own', '0'); }
    _parts() { const m = /^\s*([-+]?[\d.]+(?:e[-+]?\d+)?)(deg|grad|rad|turn)?\s*$/i.exec((this._el ? this._el.getAttribute(this._attr) : this._own) || '0'); return m ? [parseFloat(m[1]), lower(m[2] || '')] : [0, '']; }
    _put(s) { if (this._el) this._el.setAttribute(this._attr, s); else this._own = s; }
    get unitType() { return { '': 1, deg: 2, rad: 3, grad: 4 }[this._parts()[1]] || 0; }
    get value() { const p = this._parts(); return p[0] * ({ rad: 180 / Math.PI, grad: 0.9, turn: 360 }[p[1]] || 1); }
    set value(v) { this._put(String(+v)); }
    get valueInSpecifiedUnits() { return this._parts()[0]; }
    set valueInSpecifiedUnits(v) { this._put(+v + this._parts()[1]); }
    get valueAsString() { return this._parts().join(''); }
    set valueAsString(v) { this._put(String(v)); }
    newValueSpecifiedUnits(type, v) { if (!(type >= 1 && type <= 4)) fail('NotSupportedError'); this._put(+v + ['', '', 'deg', 'rad', 'grad'][type]); }
    convertToSpecifiedUnits(type) { if (!(type >= 1 && type <= 4)) fail('NotSupportedError'); this._put(this.value / [0, 1, 1, 180 / Math.PI, 0.9][type] + ['', '', 'deg', 'rad', 'grad'][type]); }
  }
  constants(SVGAngle, 'SVG_ANGLETYPE_UNKNOWN SVG_ANGLETYPE_UNSPECIFIED SVG_ANGLETYPE_DEG SVG_ANGLETYPE_RAD SVG_ANGLETYPE_GRAD');
  // Points write themselves back into the list they are in.
  let ListedPoint = null;
  const svgPoint = (x, y) => {
    if (!ListedPoint) {
      ListedPoint = class extends DOMPoint {
        get x() { return this._p[0]; } set x(v) { this._p[0] = +v; if (this._list) this._list._write(); }
        get y() { return this._p[1]; } set y(v) { this._p[1] = +v; if (this._list) this._list._write(); }
        _text() { return this._p[0] + ' ' + this._p[1]; }
        _copy() { return svgPoint(this._p[0], this._p[1]); }
      };
    }
    const p = new ListedPoint(x, y);
    def(p, '_list', null);
    return p;
  };
  // One step of a transform attribute.
  class SVGTransform {
    constructor() { def(this, '_list', null); def(this, '_t', 1); def(this, '_m', null); def(this, '_a', 0); def(this, '_s', 'matrix(1 0 0 1 0 0)'); }
    get type() { return this._t; }
    get matrix() { if (!this._m) this._m = new DOMMatrix(); return this._m; }
    get angle() { return this._a; }
    _text() { return this._s; }
    _copy() { const c = new SVGTransform(); c._t = this._t; c._s = this._s; c._m = this._m; c._a = this._a; return c; }
    _set(t, s, m, a) { this._t = t; this._s = s; this._m = m; this._a = a || 0; if (this._list) this._list._write(); }
    setMatrix(m) { m = DOMMatrix.fromMatrix(m); this._set(1, 'matrix(' + [m.a, m.b, m.c, m.d, m.e, m.f].join(' ') + ')', m); }
    setTranslate(x, y) { this._set(2, 'translate(' + (+x) + ' ' + (+y) + ')', new DOMMatrix().translateSelf(+x, +y)); }
    setScale(x, y) { this._set(3, 'scale(' + (+x) + ' ' + (+y) + ')', new DOMMatrix().scaleSelf(+x, +y)); }
    setRotate(a, cx, cy) { cx = +cx || 0; cy = +cy || 0; this._set(4, 'rotate(' + (+a) + ' ' + cx + ' ' + cy + ')', new DOMMatrix().translateSelf(cx, cy).rotateSelf(+a).translateSelf(-cx, -cy), +a); }
    setSkewX(a) { this._set(5, 'skewX(' + (+a) + ')', new DOMMatrix().skewXSelf(+a), +a); }
    setSkewY(a) { this._set(6, 'skewY(' + (+a) + ')', new DOMMatrix().skewYSelf(+a), +a); }
  }
  constants(SVGTransform, 'SVG_TRANSFORM_UNKNOWN SVG_TRANSFORM_MATRIX SVG_TRANSFORM_TRANSLATE SVG_TRANSFORM_SCALE SVG_TRANSFORM_ROTATE SVG_TRANSFORM_SKEWX SVG_TRANSFORM_SKEWY');
  // An attribute that is a list: it is read again when the attribute has changed, and what is done
  // to the list or to something in it is written into the attribute.
  const listed = {
    get(t, k) { const i = index(k); return i >= 0 ? t._sync()[i] : Reflect.get(t, k, t); },
    set(t, k, v) { const i = index(k); if (i >= 0) t.replaceItem(v, i); else t[k] = v; return true; },
    has(t, k) { const i = index(k); return i >= 0 ? i < t._sync().length : k in t; },
  };
  class SVGList {
    constructor(el, attr) { def(this, '_el', el); def(this, '_attr', attr); def(this, '_src', null); def(this, '_items', []); def(this, '_self', this); return new Proxy(this, listed); }
    _sync() {
      const s = this._el.getAttribute(this._attr) || '';
      if (s !== this._src) { this._src = s; this._items = this._read(s); for (const t of this._items) t._list = this._self; }
      return this._items;
    }
    _write() { this._src = this._items.map((t) => t._text()).join(' '); this._el.setAttribute(this._attr, this._src); }
    // What is in another list already is copied out of it.
    _take(t) { t = this._own(t); if (!t) throw new TypeError('This list does not hold such things'); if (t._list) t = t._copy(); t._list = this._self; return t; }
    _at(i) { i >>>= 0; if (i >= this._sync().length) fail('IndexSizeError'); return i; }
    get numberOfItems() { return this._sync().length; }
    get length() { return this._sync().length; }
    getItem(i) { return this._sync()[this._at(i)]; }
    clear() { this._sync(); this._items = []; this._write(); }
    initialize(t) { this._sync(); t = this._take(t); this._items = [t]; this._write(); return t; }
    appendItem(t) { this._sync(); t = this._take(t); this._items.push(t); this._write(); return t; }
    insertItemBefore(t, i) { this._sync(); t = this._take(t); this._items.splice(Math.min(i >>> 0, this._items.length), 0, t); this._write(); return t; }
    replaceItem(t, i) { i = this._at(i); t = this._take(t); this._items[i]._list = null; this._items[i] = t; this._write(); return t; }
    removeItem(i) { const t = this._sync().splice(this._at(i), 1)[0]; t._list = null; this._write(); return t; }
    [Symbol.iterator]() { return this._sync()[Symbol.iterator](); }
  }
  const words = (s) => s.trim().split(/[\s,]+/).filter(Boolean);
  class SVGNumberList extends SVGList { _read(s) { return words(s).map((v) => new SVGNumber(parseFloat(v))); } _own(t) { return t instanceof SVGNumber ? t : null; } }
  class SVGLengthList extends SVGList {
    _read(s) { return words(s).map((v) => this._own(new SVGLength(this._el, null, '0', v))); }
    _own(t) { if (!(t instanceof SVGLength)) return null; if (t._attr) t = t._copy(); def(t, '_axis', this._attr); t._el = this._el; return t; }
  }
  class SVGPointList extends SVGList {
    _read(s) { const v = (s.match(/[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi) || []).map(Number), out = []; for (let i = 0; i + 1 < v.length; i += 2) out.push(svgPoint(v[i], v[i + 1])); return out; }
    _own(t) { return t instanceof DOMPointReadOnly ? (t._text ? t : svgPoint(t.x, t.y)) : null; }
  }
  class SVGTransformList extends SVGList {
    _read(text) {
      const out = [], re = /(matrix|translate|scale|rotate|skewX|skewY)\s*\(([^)]*)\)/g;
      for (let m; (m = re.exec(text));) {
        const v = words(m[2]).map(Number), t = new SVGTransform();
        if (m[1] === 'matrix' && v.length === 6) t.setMatrix({ a: v[0], b: v[1], c: v[2], d: v[3], e: v[4], f: v[5] });
        else if (m[1] === 'translate') t.setTranslate(v[0] || 0, v[1] || 0);
        else if (m[1] === 'scale') t.setScale(v[0], v.length > 1 ? v[1] : v[0]);
        else if (m[1] === 'rotate') t.setRotate(v[0] || 0, v[1], v[2]);
        else if (m[1] === 'skewX') t.setSkewX(v[0] || 0);
        else if (m[1] === 'skewY') t.setSkewY(v[0] || 0);
        else continue;
        out.push(t);
      }
      return out;
    }
    _own(t) { return t instanceof SVGTransform ? t : null; }
    createSVGTransformFromMatrix(m) { const t = new SVGTransform(); t.setMatrix(m); return t; }
    consolidate() {
      const items = this._sync();
      if (!items.length) return null;
      const m = new DOMMatrix();
      for (const t of items) m.multiplySelf(t.matrix);
      return this.initialize(this.createSVGTransformFromMatrix(m));
    }
  }
  class SVGStringList extends SVGList { _read(s) { return words(s); } }
  // How a view box is fitted.
  const SVG_ALIGN = ['', 'none', 'xMinYMin', 'xMidYMin', 'xMaxYMin', 'xMinYMid', 'xMidYMid', 'xMaxYMid', 'xMinYMax', 'xMidYMax', 'xMaxYMax'];
  class SVGPreserveAspectRatio {
    constructor(el) { def(this, '_el', el); }
    _parts() { const v = words(this._el.getAttribute('preserveAspectRatio') || ''); const i = SVG_ALIGN.indexOf(v[0]); return i > 0 ? [i, v[1] === 'slice' ? 2 : 1] : [6, 1]; }
    _put(a, m) { this._el.setAttribute('preserveAspectRatio', SVG_ALIGN[a] + (a === 1 ? '' : m === 2 ? ' slice' : ' meet')); }
    get align() { return this._parts()[0]; }
    set align(v) { if (!(v >= 1 && v <= 10)) throw new TypeError('No such alignment'); this._put(+v, this._parts()[1]); }
    get meetOrSlice() { return this._parts()[1]; }
    set meetOrSlice(v) { if (!(v >= 1 && v <= 2)) throw new TypeError('Neither meet nor slice'); this._put(this._parts()[0], +v); }
  }
  constants(SVGPreserveAspectRatio, 'SVG_PRESERVEASPECTRATIO_UNKNOWN ' + SVG_ALIGN.slice(1).map((a) => 'SVG_PRESERVEASPECTRATIO_' + a.toUpperCase()).join(' '));
  constants(SVGPreserveAspectRatio, 'SVG_MEETORSLICE_UNKNOWN SVG_MEETORSLICE_MEET SVG_MEETORSLICE_SLICE');
  class SVGUnitTypes {}
  constants(SVGUnitTypes, 'SVG_UNIT_TYPE_UNKNOWN SVG_UNIT_TYPE_USERSPACEONUSE SVG_UNIT_TYPE_OBJECTBOUNDINGBOX');
  // The value scripts see is the one that is written: an animation element does not change it.
  const animated = (name, make) => { const c = class { constructor(...a) { const v = make(...a); def(this, 'baseVal', v); def(this, 'animVal', v); } }; Object.defineProperty(c, 'name', { value: name }); return c; };
  const SVGAnimatedLength = animated('SVGAnimatedLength', (el, attr, or) => new SVGLength(el, attr, or));
  const SVGAnimatedAngle = animated('SVGAnimatedAngle', (el, attr) => new SVGAngle(el, attr));
  const SVGAnimatedLengthList = animated('SVGAnimatedLengthList', (el, attr) => new SVGLengthList(el, attr));
  const SVGAnimatedNumberList = animated('SVGAnimatedNumberList', (el, attr) => new SVGNumberList(el, attr));
  const SVGAnimatedTransformList = animated('SVGAnimatedTransformList', (el, attr) => new SVGTransformList(el, attr));
  const SVGAnimatedPreserveAspectRatio = animated('SVGAnimatedPreserveAspectRatio', (el) => new SVGPreserveAspectRatio(el));
  // The same for values that are not objects: `read` makes one of the attribute (or null), `text` the other way.
  const animatedValue = (name, read, text) => {
    const c = class {
      constructor(el, attr, or) { def(this, '_el', el); def(this, '_attr', attr); def(this, '_or', or); }
      get baseVal() { return read(this._el.getAttribute(this._attr), this._or); }
      set baseVal(v) { this._el.setAttribute(this._attr, text(v, this._or)); }
      get animVal() { return this.baseVal; }
    };
    Object.defineProperty(c, 'name', { value: name });
    return c;
  };
  const SVGAnimatedString = animatedValue('SVGAnimatedString', (s, or) => (s === null ? or || '' : s), String);
  const SVGAnimatedNumber = animatedValue('SVGAnimatedNumber', (s, or) => { const v = parseFloat(s); return isNaN(v) ? +or || 0 : v; }, (v) => String(+v));
  const SVGAnimatedInteger = animatedValue('SVGAnimatedInteger', (s, or) => { const v = parseInt(s, 10); return isNaN(v) ? +or || 0 : v; }, (v) => String(v | 0));
  const SVGAnimatedBoolean = animatedValue('SVGAnimatedBoolean', (s) => s === 'true', (v) => String(!!v));
  // `or` is the number of the usual word and then the words, counted from one.
  const SVGAnimatedEnumeration = animatedValue('SVGAnimatedEnumeration', (s, or) => { const i = or.indexOf(s, 1); return i > 0 ? i : or[0]; },
    (v, or) => { if (!(v >= 1 && v < or.length)) throw new TypeError('No such value: ' + v); return or[v >>> 0]; });
  // The view box as a rectangle whose parts can be set.
  class SVGAnimatedRect {
    constructor(el, attr) { def(this, '_el', el); def(this, '_attr', attr); def(this, '_rect', null); }
    get baseVal() {
      const el = this._el, attr = this._attr;
      if (!this._rect) {
        const read = () => { const v = words(el.getAttribute(attr) || '').map(Number); return v.length === 4 && v.every(isFinite) ? v : [0, 0, 0, 0]; };
        const r = this._rect = new DOMRect();
        ['x', 'y', 'width', 'height'].forEach((k, i) => Object.defineProperty(r, k, { get() { return read()[i]; }, set(n) { const v = read(); v[i] = +n; el.setAttribute(attr, v.join(' ')); }, enumerable: true }));
        Object.defineProperty(r, '_r', { get: read });
      }
      return this._rect;
    }
    get animVal() { return this.baseVal; }
  }
  const SVG_KINDS = { '': SVGAnimatedLength, '#': SVGAnimatedNumber, '%': SVGAnimatedInteger, $: SVGAnimatedString, '=': SVGAnimatedEnumeration, '!': SVGAnimatedBoolean, '&': SVGAnimatedTransformList, '~': SVGAnimatedLengthList,
    '^': SVGAnimatedNumberList, '?': SVGAnimatedRect, '+': SVGAnimatedPreserveAspectRatio, '/': SVGAnimatedAngle };
  const SVG_BOTH = ',userSpaceOnUse,objectBoundingBox';
  // Give a class the attributes named, each as `name`, `name:usual` or `name:usual:attribute` after the sign
  // of its kind. Each object is made once for an element.
  const svgAttrs = (cls, spec) => {
    for (const one of spec.split(' ').filter(Boolean)) {
      const sign = /^[a-z]/i.test(one) ? '' : one[0], [name, usual, from] = one.slice(sign.length).split(':'), key = '_a_' + name, kind = SVG_KINDS[sign];
      const or = sign === '=' ? usual.split(',').map((v, i) => (i ? v : +v)) : usual;
      Object.defineProperty(cls.prototype, name, { get() { if (!this[key]) def(this, key, new kind(this, from || name, or)); return this[key]; }, configurable: true, enumerable: true });
    }
  };
  class SVGElement extends Element {
    get className() { if (!this._cls) def(this, '_cls', new SVGAnimatedString(this, 'class')); return this._cls; }
    set className(v) { /* read only */ }
    get style() { if (!this._style) def(this, '_style', styleOf(this)); return this._style; }
    set style(v) { this.setAttribute('style', String(v)); }
    get ownerSVGElement() { for (let p = this.parentNode; p; p = p.parentNode) if (p instanceof SVGSVGElement) return p; return null; }
    get viewportElement() { return this.ownerSVGElement; }
    // The drawing itself has a box in the page; what is in it is placed by the drawing.
    getBoundingClientRect() {
      if (this instanceof SVGSVGElement && !(this.parentNode instanceof SVGElement)) return Element.prototype.getBoundingClientRect.call(this);
      const r = svgAsk(this, 'rect');
      return r ? new DOMRect(r[0] - goneX(this), r[1] - goneY(this), r[2] - r[0], r[3] - r[1]) : new DOMRect(0, 0, 0, 0);
    }
    getClientRects() {
      if (this instanceof SVGSVGElement && !(this.parentNode instanceof SVGElement)) return Element.prototype.getClientRects.call(this);
      return svgAsk(this, 'rect') ? [this.getBoundingClientRect()] : [];
    }
  }
  // What it shares with the elements of HTML.
  for (const k of Object.getOwnPropertyNames(HTMLElement.prototype)) {
    if (/^(dataset|tabIndex|nonce|focus|blur|on[a-z]+)$/.test(k)) Object.defineProperty(SVGElement.prototype, k, Object.getOwnPropertyDescriptor(HTMLElement.prototype, k));
  }
  const svgMatrix = (v) => (v ? new DOMMatrix([v[0], v[1], v[2], v[3], v[4], v[5]]) : null);
  class SVGGraphicsElement extends SVGElement {
    getBBox() { const r = svgAsk(this, 'bbox'); return r ? new DOMRect(r[0], r[1], r[2], r[3]) : new DOMRect(0, 0, 0, 0); }
    getCTM() { return svgMatrix(svgAsk(this, 'ctm')); }
    getScreenCTM() { const v = svgAsk(this, 'screen'); return v ? new DOMMatrix([v[0], v[1], v[2], v[3], v[4] - goneX(this), v[5] - goneY(this)]) : null; }
    get nearestViewportElement() { return this.ownerSVGElement; }
    get farthestViewportElement() { let top = null; for (let p = this.ownerSVGElement; p; p = p.ownerSVGElement) top = p; return top; }
    get requiredExtensions() { return new SVGStringList(this, 'requiredExtensions'); }
    get systemLanguage() { return new SVGStringList(this, 'systemLanguage'); }
  }
  svgAttrs(SVGGraphicsElement, '&transform');
  // The shapes in a drawing whose boxes meet a rectangle of its units, or lie in it.
  const svgWithin = (top, el, r, whole) => {
    if (!el.getBBox || el instanceof SVGSVGElement || !(el instanceof SVGGeometryElement || el instanceof SVGTextContentElement || /^(image|use|foreignObject)$/.test(el.localName))) return false;
    const b = svgAsk(el, 'rect'), m = top.getScreenCTM();
    if (!b || !m) return false;
    const sx = goneX(el), sy = goneY(el), p = m.inverse().transformPoint({ x: b[0] - sx, y: b[1] - sy }), q = m.inverse().transformPoint({ x: b[2] - sx, y: b[3] - sy });
    const [x0, y0, x1, y1] = [Math.min(p.x, q.x), Math.min(p.y, q.y), Math.max(p.x, q.x), Math.max(p.y, q.y)], [rx, ry] = [r.x + r.width, r.y + r.height];
    return whole ? x0 >= r.x && y0 >= r.y && x1 <= rx && y1 <= ry : x1 > r.x && y1 > r.y && x0 < rx && y0 < ry;
  };
  class SVGSVGElement extends SVGGraphicsElement {
    getElementById(id) { return wrap(N.byId(this[ID], String(id), false)); }
    get currentScale() { return 1; }
    set currentScale(v) {}
    get currentTranslate() { return new DOMPoint(0, 0); }
    createSVGPoint() { return svgPoint(0, 0); }
    createSVGMatrix() { return new DOMMatrix(); }
    createSVGRect() { return new DOMRect(0, 0, 0, 0); }
    createSVGNumber() { return new SVGNumber(0); }
    createSVGLength() { return new SVGLength(null, null); }
    createSVGAngle() { return new SVGAngle(); }
    createSVGTransform() { return new SVGTransform(); }
    createSVGTransformFromMatrix(m) { const t = new SVGTransform(); t.setMatrix(m); return t; }
    checkIntersection(el, r) { return svgWithin(this, el, r, false); }
    checkEnclosure(el, r) { return svgWithin(this, el, r, true); }
    getIntersectionList(r, under) { return Array.from((under || this).querySelectorAll('*')).filter((el) => svgWithin(this, el, r, false)); }
    getEnclosureList(r, under) { return Array.from((under || this).querySelectorAll('*')).filter((el) => svgWithin(this, el, r, true)); }
    suspendRedraw() { return 0; }
    unsuspendRedraw() {} unsuspendRedrawAll() {} forceRedraw() {}
    pauseAnimations() {} unpauseAnimations() {}
    animationsPaused() { return false; }
    getCurrentTime() { return svgAsk(this, 'time')[0]; }
    setCurrentTime() {}
    deselectAll() {}
  }
  class SVGGeometryElement extends SVGGraphicsElement {
    getTotalLength() { const r = svgAsk(this, 'length'); return r ? r[0] : 0; }
    getPointAtLength(d) { const r = svgAsk(this, 'point', d); return new DOMPoint(r ? r[0] : 0, r ? r[1] : 0); }
    isPointInFill(p) { const r = svgAsk(this, 'fill', p ? p.x : 0, p ? p.y : 0); return !!(r && r[0]); }
    isPointInStroke(p) { const r = svgAsk(this, 'stroke', p ? p.x : 0, p ? p.y : 0); return !!(r && r[0]); }
  }
  svgAttrs(SVGGeometryElement, '#pathLength');
  const svgChar = (el, i) => { const r = i >= 0 ? svgAsk(el, 'char', i) : null; if (!r) fail('IndexSizeError'); return r; };
  class SVGTextContentElement extends SVGGraphicsElement {
    getNumberOfChars() { const r = svgAsk(this, 'chars'); return r ? r[0] : this.textContent.length; }
    getComputedTextLength() { const r = svgAsk(this, 'text'); return r ? r[0] : 0; }
    getSubStringLength(i, n) { if (!(i >= 0 && i < this.getNumberOfChars())) fail('IndexSizeError'); return svgAsk(this, 'sub', i, n)[0]; }
    getStartPositionOfChar(i) { const r = svgChar(this, i); return new DOMPoint(r[0], r[1]); }
    getEndPositionOfChar(i) { const r = svgChar(this, i); return new DOMPoint(r[2], r[3]); }
    getExtentOfChar(i) { const r = svgChar(this, i); return new DOMRect(r[4], r[5], r[6], r[7]); }
    getRotationOfChar(i) { return svgChar(this, i)[8]; }
    getCharNumAtPosition(p) { const r = svgAsk(this, 'charAt', p && p.x, p && p.y); return r ? r[0] : -1; }
    selectSubString() {}
  }
  svgAttrs(SVGTextContentElement, 'textLength =lengthAdjust:1,spacing,spacingAndGlyphs');
  constants(SVGTextContentElement, 'LENGTHADJUST_UNKNOWN LENGTHADJUST_SPACING LENGTHADJUST_SPACINGANDGLYPHS');
  class SVGTextPositioningElement extends SVGTextContentElement {}
  svgAttrs(SVGTextPositioningElement, '~x ~y ~dx ~dy ^rotate');
  class SVGGradientElement extends SVGElement {}
  svgAttrs(SVGGradientElement, '=gradientUnits:2' + SVG_BOTH + ' &gradientTransform =spreadMethod:1,pad,reflect,repeat');
  constants(SVGGradientElement, 'SVG_SPREADMETHOD_UNKNOWN SVG_SPREADMETHOD_PAD SVG_SPREADMETHOD_REFLECT SVG_SPREADMETHOD_REPEAT');
  class SVGComponentTransferFunctionElement extends SVGElement {}
  svgAttrs(SVGComponentTransferFunctionElement, '=type:1,identity,table,discrete,linear,gamma ^tableValues #slope:1 #intercept #amplitude:1 #exponent:1 #offset');
  constants(SVGComponentTransferFunctionElement, 'SVG_FECOMPONENTTRANSFER_TYPE_UNKNOWN SVG_FECOMPONENTTRANSFER_TYPE_IDENTITY SVG_FECOMPONENTTRANSFER_TYPE_TABLE SVG_FECOMPONENTTRANSFER_TYPE_DISCRETE SVG_FECOMPONENTTRANSFER_TYPE_LINEAR SVG_FECOMPONENTTRANSFER_TYPE_GAMMA');
  class SVGAnimationElement extends SVGElement {
    get targetElement() { const h = this.getAttribute('href') || this.getAttribute('xlink:href'); return h ? (h[0] === '#' ? this.ownerDocument.getElementById(h.slice(1)) : null) : this.parentNode instanceof SVGElement ? this.parentNode : null; }
    get requiredExtensions() { return new SVGStringList(this, 'requiredExtensions'); }
    get systemLanguage() { return new SVGStringList(this, 'systemLanguage'); }
    getStartTime() { const r = svgAsk(this, 'timing'); if (!r) fail('InvalidStateError'); return r[0]; }
    getSimpleDuration() { const r = svgAsk(this, 'timing'); if (!r || !isFinite(r[1])) fail('NotSupportedError'); return r[1]; }
    getCurrentTime() { return svgAsk(this, 'time')[0]; }
    beginElement() { this.beginElementAt(0); }
    beginElementAt(by) { svgAsk(this, 'begin', by); }
    endElement() { this.endElementAt(0); }
    endElementAt(by) { svgAsk(this, 'end', by); }
  }
  const svgProto = {}, svgClasses = { SVGElement, SVGGraphicsElement, SVGSVGElement, SVGGeometryElement, SVGTextContentElement, SVGTextPositioningElement, SVGGradientElement, SVGComponentTransferFunctionElement, SVGAnimationElement,
    SVGLength, SVGNumber, SVGAngle, SVGTransform, SVGLengthList, SVGNumberList, SVGPointList, SVGTransformList, SVGStringList, SVGPreserveAspectRatio, SVGUnitTypes, SVGAnimatedLength, SVGAnimatedAngle, SVGAnimatedString,
    SVGAnimatedNumber, SVGAnimatedInteger, SVGAnimatedBoolean, SVGAnimatedEnumeration, SVGAnimatedRect, SVGAnimatedLengthList, SVGAnimatedNumberList, SVGAnimatedTransformList, SVGAnimatedPreserveAspectRatio };
  const SVG_BOX = 'x y width height', SVG_HREF = ' $href', SVG_FE = ' x y width:100% height:100% $result', SVG_IN = ' $in1::in', SVG_IN2 = SVG_IN + ' $in2', SVG_FIT = ' ?viewBox +preserveAspectRatio', SVG_CHANNELS = ':4,R,G,B,A';
  const SVG_TAGS = {
    svg: ['SVG', SVGSVGElement, 'x y width:100% height:100%' + SVG_FIT], g: ['G', SVGGraphicsElement], defs: ['Defs', SVGGraphicsElement],
    rect: ['Rect', SVGGeometryElement, SVG_BOX + ' rx ry'], circle: ['Circle', SVGGeometryElement, 'cx cy r'],
    ellipse: ['Ellipse', SVGGeometryElement, 'cx cy rx ry'], line: ['Line', SVGGeometryElement, 'x1 y1 x2 y2'],
    path: ['Path', SVGGeometryElement], polygon: ['Polygon', SVGGeometryElement], polyline: ['Polyline', SVGGeometryElement],
    image: ['Image', SVGGraphicsElement, SVG_BOX + SVG_HREF + ' +preserveAspectRatio'], use: ['Use', SVGGraphicsElement, SVG_BOX + SVG_HREF],
    text: ['Text', SVGTextPositioningElement], tspan: ['TSpan', SVGTextPositioningElement], textPath: ['TextPath', SVGTextContentElement, 'startOffset =method:1,align,stretch =spacing:2,auto,exact' + SVG_HREF],
    title: ['Title', SVGElement], desc: ['Desc', SVGElement], style: ['Style', SVGElement], script: ['Script', SVGElement, SVG_HREF], a: ['A', SVGGraphicsElement, '$target' + SVG_HREF],
    symbol: ['Symbol', SVGGraphicsElement, SVG_FIT], switch: ['Switch', SVGGraphicsElement], foreignObject: ['ForeignObject', SVGGraphicsElement, SVG_BOX],
    marker: ['Marker', SVGElement, 'refX refY markerWidth:3 markerHeight:3 =markerUnits:2,userSpaceOnUse,strokeWidth /orientAngle::orient' + SVG_FIT],
    clipPath: ['ClipPath', SVGElement, '&transform =clipPathUnits:1' + SVG_BOTH], mask: ['Mask', SVGElement, 'x:-10% y:-10% width:120% height:120% =maskUnits:2' + SVG_BOTH + ' =maskContentUnits:1' + SVG_BOTH],
    pattern: ['Pattern', SVGElement, SVG_BOX + ' =patternUnits:2' + SVG_BOTH + ' =patternContentUnits:1' + SVG_BOTH + ' &patternTransform' + SVG_FIT + SVG_HREF],
    linearGradient: ['LinearGradient', SVGGradientElement, 'x1:0% y1:0% x2:100% y2:0%' + SVG_HREF], radialGradient: ['RadialGradient', SVGGradientElement, 'cx:50% cy:50% r:50% fx:50% fy:50% fr:0%' + SVG_HREF],
    stop: ['Stop', SVGElement], metadata: ['Metadata', SVGElement], view: ['View', SVGElement, SVG_FIT],
    filter: ['Filter', SVGElement, 'x:-10% y:-10% width:120% height:120% =filterUnits:2' + SVG_BOTH + ' =primitiveUnits:1' + SVG_BOTH + SVG_HREF],
    animate: ['Animate', SVGAnimationElement], set: ['Set', SVGAnimationElement], animateMotion: ['AnimateMotion', SVGAnimationElement], animateTransform: ['AnimateTransform', SVGAnimationElement], mpath: ['MPath', SVGElement, SVG_HREF],
    feBlend: ['FEBlend', SVGElement, SVG_IN2 + ' =mode:1,normal,multiply,screen,darken,lighten,overlay,color-dodge,color-burn,hard-light,soft-light,difference,exclusion,hue,saturation,color,luminosity' + SVG_FE],
    feColorMatrix: ['FEColorMatrix', SVGElement, SVG_IN + ' =type:1,matrix,saturate,hueRotate,luminanceToAlpha ^values' + SVG_FE], feComponentTransfer: ['FEComponentTransfer', SVGElement, SVG_IN + SVG_FE],
    feComposite: ['FEComposite', SVGElement, SVG_IN2 + ' =operator:1,over,in,out,atop,xor,arithmetic,lighter #k1 #k2 #k3 #k4' + SVG_FE],
    feConvolveMatrix: ['FEConvolveMatrix', SVGElement, SVG_IN + ' ^kernelMatrix #divisor:1 #bias %targetX %targetY =edgeMode:1,duplicate,wrap,none !preserveAlpha' + SVG_FE],
    feDiffuseLighting: ['FEDiffuseLighting', SVGElement, SVG_IN + ' #surfaceScale:1 #diffuseConstant:1' + SVG_FE], feSpecularLighting: ['FESpecularLighting', SVGElement, SVG_IN + ' #surfaceScale:1 #specularConstant:1 #specularExponent:1' + SVG_FE],
    feDisplacementMap: ['FEDisplacementMap', SVGElement, SVG_IN2 + ' #scale =xChannelSelector' + SVG_CHANNELS + ' =yChannelSelector' + SVG_CHANNELS + SVG_FE],
    feDropShadow: ['FEDropShadow', SVGElement, SVG_IN + ' #dx:2 #dy:2' + SVG_FE], feFlood: ['FEFlood', SVGElement, SVG_FE], feGaussianBlur: ['FEGaussianBlur', SVGElement, SVG_IN + SVG_FE],
    feImage: ['FEImage', SVGElement, '+preserveAspectRatio' + SVG_HREF + SVG_FE], feMerge: ['FEMerge', SVGElement, SVG_FE], feMergeNode: ['FEMergeNode', SVGElement, SVG_IN],
    feMorphology: ['FEMorphology', SVGElement, SVG_IN + ' =operator:1,erode,dilate' + SVG_FE], feOffset: ['FEOffset', SVGElement, SVG_IN + ' #dx #dy' + SVG_FE], feTile: ['FETile', SVGElement, SVG_IN + SVG_FE],
    feTurbulence: ['FETurbulence', SVGElement, '%numOctaves:1 #seed =stitchTiles:2,stitch,noStitch =type:2,fractalNoise,turbulence' + SVG_FE],
    feDistantLight: ['FEDistantLight', SVGElement, '#azimuth #elevation'], fePointLight: ['FEPointLight', SVGElement, '#x #y #z'],
    feSpotLight: ['FESpotLight', SVGElement, '#x #y #z #pointsAtX #pointsAtY #pointsAtZ #specularExponent:1 #limitingConeAngle'],
    feFuncR: ['FEFuncR', SVGComponentTransferFunctionElement], feFuncG: ['FEFuncG', SVGComponentTransferFunctionElement], feFuncB: ['FEFuncB', SVGComponentTransferFunctionElement], feFuncA: ['FEFuncA', SVGComponentTransferFunctionElement],
  };
  for (const tag in SVG_TAGS) {
    const [name, base, attrs] = SVG_TAGS[tag];
    const full = 'SVG' + name + 'Element';
    const cls = tag === 'svg' ? SVGSVGElement : class extends base {};
    Object.defineProperty(cls, 'name', { value: full });
    svgAttrs(cls, attrs || '');
    svgProto[tag] = cls.prototype;
    svgClasses[full] = cls;
  }
  const svgGetters = (tags, o) => { for (const t of tags.split(' ')) for (const k in o) Object.defineProperty(svgProto[t], k, { get: o[k], configurable: true, enumerable: true }); };
  const svgPoints = function () { if (!this._pts) def(this, '_pts', new SVGPointList(this, 'points')); return this._pts; };
  svgGetters('polygon polyline', { points: svgPoints, animatedPoints: svgPoints });
  // An address may be written the old way.
  svgGetters('a use image textPath linearGradient radialGradient pattern filter script mpath feImage', { href() { if (!this._href) def(this, '_href', new SVGAnimatedString(this, this.hasAttribute('href') || !this.hasAttribute('xlink:href') ? 'href' : 'xlink:href')); return this._href; } });
  const svgHalf = (attr, i) => function () { return new (animatedValue('SVGAnimatedNumber', (s) => { const v = words(s || '').map(Number); return (v.length > i ? v[i] : v[0]) || 0; }))(this, attr); };
  svgGetters('feGaussianBlur feDropShadow', { stdDeviationX: svgHalf('stdDeviation', 0), stdDeviationY: svgHalf('stdDeviation', 1) });
  svgGetters('feMorphology', { radiusX: svgHalf('radius', 0), radiusY: svgHalf('radius', 1) });
  svgGetters('feTurbulence', { baseFrequencyX: svgHalf('baseFrequency', 0), baseFrequencyY: svgHalf('baseFrequency', 1) });
  svgGetters('stop', { offset() { return new (animatedValue('SVGAnimatedNumber', (s) => (parseFloat(s) || 0) / (/%\s*$/.test(s) ? 100 : 1), String))(this, 'offset'); } });
  svgGetters('marker', { orientType() { return new (animatedValue('SVGAnimatedEnumeration', (s) => (s === 'auto' ? 1 : s === 'auto-start-reverse' ? 3 : 2), (v) => (v === 1 ? 'auto' : '0')))(this, 'orient'); } });
  svgProto.feGaussianBlur.setStdDeviation = function (x, y) { this.setAttribute('stdDeviation', +x + ' ' + +y); };
  Object.assign(svgProto.marker, { setOrientToAuto() { this.setAttribute('orient', 'auto'); }, setOrientToAngle(a) { this.setAttribute('orient', a.valueAsString); } });
  constants(svgClasses.SVGMarkerElement, 'SVG_MARKERUNITS_UNKNOWN SVG_MARKERUNITS_USERSPACEONUSE SVG_MARKERUNITS_STROKEWIDTH');
  constants(svgClasses.SVGMarkerElement, 'SVG_MARKER_ORIENT_UNKNOWN SVG_MARKER_ORIENT_AUTO SVG_MARKER_ORIENT_ANGLE');
  // ---------------------------------------------------------------- wrappers
  function wrap(id) {
    if (id === null || id === undefined || id < 0) return null;
    let w = cache.get(id);
    if (w) return w;
    let proto, ns = null, kind = null;
    switch (N.type(id)) {
      case 1: {
        const name = N.name(id);
        ns = N.ns(id);
        if (ns === null) proto = protoFor[name] || (name.includes('-') ? HTMLElement.prototype : HTMLUnknownElement.prototype);
        else if (ns === SVG_NS) proto = svgProto[name] || SVGElement.prototype;
        else proto = Element.prototype;
        break;
      }
      case 3: proto = xmlSeen && N.cdata(id) ? CDATASection.prototype : Text.prototype; break;
      case 7: proto = ProcessingInstruction.prototype; break;
      case 8: proto = Comment.prototype; break;
      case 9:
        kind = N.docKind(id);
        if (id !== 0) docsMade = true;
        if (kind) xmlSeen = prefixSeen = true;
        proto = kind ? XMLDocument.prototype : Document.prototype;
        break;
      case 10: proto = DocumentType.prototype; break;
      default: proto = N.host(id) === null ? DocumentFragment.prototype : ShadowRoot.prototype;
    }
    w = Object.create(proto);
    def(w, ID, id);
    if (ns !== null) def(w, '_ns', ns === '' ? null : ns);
    if (kind) { def(w, '_xml', true); def(w, '_type', kind[0]); def(w, '_charset', kind[1]); }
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
  const isText = (n) => { const t = typeOf(n); return t === 3 || t === 7 || t === 8; };
  class Range {
    constructor(doc = document) { def(this, 'sc', doc); def(this, 'so', 0); def(this, 'ec', doc); def(this, 'eo', 0); ranges.push(this); }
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
    getClientRects() {
      const out = [];
      const gx = goneX(this.sc), gy = goneY(this.sc);
      const add = (a) => { for (let i = 0; i < a.length; i += 4) out.push(new DOMRect(a[i] - gx, a[i + 1] - gy, a[i + 2] - a[i], a[i + 3] - a[i + 1])); };
      const { sc, so, ec, eo } = this;
      const text = (id, from, to) => add(N.textRects(id, from, to));
      if (sc === ec && isText(sc)) { text(sc[ID], so, eo); return out; }
      const visit = (id) => {
        const n = wrap(id), t = N.type(id);
        if (!this.intersectsNode(n)) return;
        if (t === 3) text(id, n === sc ? so : 0, n === ec ? eo : n.data.length);
        else if (t === 1) {
          const p = n.parentNode, i = indexOf(n);
          // An element wholly inside counts as its own box, and nothing in it is counted again.
          if (cmpPoints(sc, so, p, i) <= 0 && cmpPoints(p, i + 1, ec, eo) <= 0) for (const r of n.getClientRects()) out.push(r);
          else for (const c of N.children(id)) visit(c);
        }
      };
      const top = this.commonAncestorContainer;
      for (const c of N.children(top[ID])) visit(c);
      return out;
    }
    getBoundingClientRect() {
      const all = this.getClientRects();
      const rs = all.some((r) => r.width || r.height) ? all.filter((r) => r.width || r.height) : all.slice(0, 1);
      if (!rs.length) return new DOMRect(0, 0, 0, 0);
      const l = Math.min(...rs.map((r) => r.left)), t = Math.min(...rs.map((r) => r.top));
      return new DOMRect(l, t, Math.max(...rs.map((r) => r.right)) - l, Math.max(...rs.map((r) => r.bottom)) - t);
    }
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
    createContextualFragment(text) {
      if (!arguments.length) throw new TypeError('1 argument required');
      const at = this.sc, el = typeOf(at) === 1 ? at : at.parentElement;
      const id = markup(String(text), el && !(N.ns(el[ID]) === null && el.localName === 'html' && !inXml(el)) ? el : null), f = wrap(id);
      // The elements around a page are left out, as they are when markup is read as HTML.
      if (el && inXml(el)) for (let n = f.firstChild; n;) {
        if (typeOf(n) !== 1 || n.namespaceURI !== HTML_NS || !/^(?:html|head|body)$/.test(n.localName)) { n = n.nextSibling; continue; }
        const first = n.firstChild || n.nextSibling;
        for (let c; (c = N.children(n[ID])[0]) !== undefined;) { N.remove(c); N.insert(id, c, n[ID]); }
        N.remove(n[ID]);
        n = first;
      }
      // These scripts, unlike those of markup set as text, do run once they are put in the page.
      for (const s of N.byTag(id, '*')) if (N.name(s) === 'script') delete wrap(s)._ran;
      const doc = at.nodeType === 9 ? at : at.ownerDocument;
      if (doc !== document) def(f, '_doc', doc);
      return f;
    }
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
  // A range that is the selection takes it along when a script moves it.
  for (const k of ['setStart', 'setEnd', 'setStartBefore', 'setStartAfter', 'setEndBefore', 'setEndAfter', 'collapse', 'selectNode', 'selectNodeContents', 'extractContents', 'deleteContents', 'insertNode', 'surroundContents']) {
    const f = Range.prototype[k];
    const own = { [k](...a) { const r = f.apply(this, a); if (this._own) selections.moved(this._own, true); return r; } }[k];
    Object.defineProperty(own, 'length', { value: f.length, configurable: true });
    def(Range.prototype, k, own);
  }
  Object.assign(Range, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
  Object.assign(Range.prototype, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
  // ---------------------------------------------------------------- Document
  // getComputedStyle: values come from the style engine and are always current.
  // The text of an element as it is shown: without what is hidden, with lines where blocks start.
  function seenText(root) {
    const css = (n, k) => N.computed(n[ID], k);
    const shown = css(root, 'display');
    if (shown === 'none' || shown === undefined || shown === '') return root.textContent;
    let out = '', lines = 0, space = false;
    const line = (n) => { lines = Math.max(lines, n); };
    const flush = () => { if (lines && out) out = out.replace(/ +$/, '') + '\n'.repeat(lines); lines = 0; };
    const walk = (n, pre, visible, upper) => {
      for (let c = n.firstChild; c; c = c.nextSibling) {
        const t = typeOf(c);
        if (t === 3) {
          if (!visible) continue;
          let s = c.data;
          if (!pre) {
            s = s.replace(/[ \t\n\r\f]+/g, ' ');
            if (s[0] === ' ' && (lines || !out || space)) s = s.slice(1);
          }
          if (!s) continue;
          flush();
          out += upper === 'uppercase' ? s.toUpperCase() : upper === 'lowercase' ? s.toLowerCase() : s;
          space = !pre && s[s.length - 1] === ' ';
        } else if (t === 1) {
          const tag = c.localName;
          if (tag === 'br') { if (visible) { flush(); out += '\n'; space = true; } continue; }
          if (/^(script|style|noscript|template|head|title|textarea|select|iframe|canvas|video|audio|object|img|input)$/.test(tag)) continue;
          const d = css(c, 'display');
          if (d === 'none') continue;
          const block = !/^(inline|contents|ruby|table-cell|table-row|table-row-group)/.test(d), gap = tag === 'p' ? 2 : 1;
          const ws = css(c, 'white-space') || '';
          if (d === 'table-cell' && c.previousElementSibling) { flush(); out += '\t'; space = true; }
          if (block || d === 'table-row') line(gap);
          walk(c, /^(pre|pre-wrap|break-spaces)$/.test(ws), css(c, 'visibility') !== 'hidden' && css(c, 'visibility') !== 'collapse', css(c, 'text-transform'));
          if (block || d === 'table-row') line(gap);
        }
      }
    };
    walk(root, /^(pre|pre-wrap|break-spaces)$/.test(css(root, 'white-space') || ''), css(root, 'visibility') !== 'hidden', css(root, 'text-transform'));
    return out.replace(/ +$/, '');
  }
  const COMPUTED = ('accent-color align-content align-items align-self alignment-baseline animation-delay animation-direction animation-duration animation-fill-mode animation-iteration-count animation-name ' +
    'animation-play-state animation-timing-function appearance aspect-ratio backdrop-filter background-attachment background-blend-mode background-clip background-color background-image ' +
    'background-origin background-position background-repeat background-size baseline-shift block-size border-block-end-color border-block-end-style border-block-end-width ' +
    'border-block-start-color border-block-start-style border-block-start-width border-bottom-color border-bottom-left-radius border-bottom-right-radius border-bottom-style border-bottom-width ' +
    'border-collapse border-end-end-radius border-end-start-radius border-inline-end-color border-inline-end-style border-inline-end-width border-inline-start-color border-inline-start-style ' +
    'border-inline-start-width border-left-color border-left-style border-left-width border-right-color border-right-style border-right-width border-spacing border-start-end-radius ' +
    'border-start-start-radius border-top-color border-top-left-radius border-top-right-radius border-top-style border-top-width bottom box-shadow box-sizing break-after break-before break-inside ' +
    'caption-side caret-color clear clip clip-path clip-rule color color-interpolation-filters color-scheme column-count column-gap column-rule-color column-rule-style column-rule-width ' +
    'column-span column-width contain contain-intrinsic-block-size contain-intrinsic-height contain-intrinsic-inline-size contain-intrinsic-size contain-intrinsic-width container-name ' +
    'container-type content content-visibility counter-increment counter-reset counter-set cursor cx cy d direction display dominant-baseline empty-cells fill fill-opacity fill-rule filter ' +
    'flex-basis flex-direction flex-grow flex-shrink flex-wrap float flood-color flood-opacity font-family font-feature-settings font-kerning font-optical-sizing font-palette font-size ' +
    'font-size-adjust font-stretch font-style font-synthesis-small-caps font-synthesis-style font-synthesis-weight font-variant font-variant-alternates font-variant-caps font-variant-east-asian ' +
    'font-variant-emoji font-variant-ligatures font-variant-numeric font-variant-position font-variation-settings font-weight grid-auto-columns grid-auto-flow grid-auto-rows grid-column-end ' +
    'grid-column-start grid-row-end grid-row-start grid-template-areas grid-template-columns grid-template-rows height hyphenate-character hyphens image-rendering inline-size inset-block-end ' +
    'inset-block-start inset-inline-end inset-inline-start isolation justify-content justify-items justify-self left letter-spacing lighting-color line-height list-style-image list-style-position ' +
    'list-style-type margin-block-end margin-block-start margin-bottom margin-inline-end margin-inline-start margin-left margin-right margin-top marker-end marker-mid marker-start mask-image ' +
    'mask-type max-block-size max-height max-inline-size max-width min-block-size min-height min-inline-size min-width mix-blend-mode object-fit object-position opacity order outline-color ' +
    'outline-offset outline-style outline-width overflow-block overflow-inline overflow-wrap overflow-x overflow-y padding-block-end padding-block-start padding-bottom padding-inline-end ' +
    'padding-inline-start padding-left padding-right padding-top paint-order pointer-events position quotes r resize right rotate row-gap rx ry scale scrollbar-color scrollbar-width stop-color ' +
    'stop-opacity stroke stroke-dasharray stroke-dashoffset stroke-linecap stroke-linejoin stroke-miterlimit stroke-opacity stroke-width tab-size table-layout text-align text-align-last ' +
    'text-anchor text-decoration text-decoration-color text-decoration-line text-decoration-skip-ink text-decoration-style text-decoration-thickness text-indent text-overflow text-shadow ' +
    'text-transform text-underline-offset text-underline-position text-wrap-mode top transform transform-box transform-origin transition-delay transition-duration transition-property ' +
    'transition-timing-function translate user-select vector-effect vertical-align visibility white-space white-space-collapse width will-change word-break word-spacing writing-mode x y z-index ' +
    '-webkit-line-clamp -webkit-text-fill-color -webkit-text-stroke-color -webkit-text-stroke-width').split(' ');
  function computedStyle(el, pseudo) {
    if (!isNode(el) || typeOf(el) !== 1) throw new TypeError('getComputedStyle needs an element');
    const m = pseudo ? /^(?:::?(before|after)|::(selection))$/i.exec(String(pseudo)) : null;
    const which = m ? (m[2] ? 3 : lower(m[1]) === 'before' ? 1 : 2) : 0;
    // Any other pseudo-element is one that has no style here.
    const none = !!pseudo && !m && String(pseudo)[0] === ':';
    const value = (k) => { k = String(k); const v = none ? undefined : N.computed(el[ID], propName(k), which); return v === undefined ? '' : v; };
    const item = (i) => COMPUTED[i] || '';
    return new Proxy({ getPropertyValue: value, getPropertyPriority() { return ''; }, item, length: COMPUTED.length, cssText: '', parentRule: null, setProperty() { fail('NoModificationAllowedError'); }, removeProperty() { fail('NoModificationAllowedError'); } }, {
      get(t, k) {
        if (k === Symbol.iterator) return () => COMPUTED[Symbol.iterator]();
        if (typeof k !== 'string') return undefined;
        if (k in t) return t[k];
        const i = index(k);
        if (i >= 0) return COMPUTED[i];
        const name = styleName(k), v = value(name);
        return v === '' && !COMPUTED.includes(name) && !known(name) ? undefined : v;
      },
      set() { fail('NoModificationAllowedError'); },
      has(t, k) { return typeof k === 'string' && (k in t || (index(k) >= 0 ? index(k) < COMPUTED.length : COMPUTED.includes(styleName(k)) || known(styleName(k)))); },
    });
  }
  // The document held by an <iframe> or <object>, loaded on first use.
  function frameDocument(el) {
    if (el._cdoc === undefined) {
      const box = N.frameBox(el[ID]), attr = el.localName === 'object' ? 'data' : 'src';
      const inline = el.localName === 'iframe' ? el.getAttribute('srcdoc') : null;
      const src = el._goto !== undefined ? el._goto : inline !== null ? '' : el.getAttribute(attr);
      if (el.localName === 'object' && src === null) { def(el, '_cdoc', null); return null; }
      // What is of another origin stays out of reach.
      const at = src ? N.urlParse(src, el.baseURI) : null;
      // It is shown, as a page of its own. So is all in a sandbox that takes its origin from it, and what came
      // from a data: address; in an object that may be a picture.
      const none = at === null || /^(about|javascript):$/.test(at[1]);
      if (none ? box & 16 : box & 16 || at[1] === 'data:' || (/^https?:$/.test(at[1]) && (opaque || at[9] !== HOME))) {
        def(el, '_cdoc', null);
        if (none) { N.farGive(el[ID], inline); farOpen(el, inline !== null ? 'about:srcdoc' : 'about:blank'); }
        else if (at[1] !== 'data:' || el.localName === 'iframe' || /^data:(text\/html|application\/(xhtml\+xml|(x-)?pdf))[;,]/i.test(at[0])) farOpen(el, at[0]);
        return null;
      }
      const loaded = N.loadDoc(src || '', el[ID]);
      // So is what the page's own origin sends on to another, and the viewer of a PDF from wherever.
      if (loaded[1] === 'far' || loaded[1] === 'pdf') { N.dropDoc(loaded[0]); def(el, '_cdoc', null); farOpen(el, at[0]); return null; }
      const doc = wrap(loaded[0]);
      // The document may have come with a policy of its own.
      if (!cspOn && N.csp('on', '', null, 0, 0)) cspOn = true;
      if (inline !== null && el._goto === undefined) N.parseDoc(doc[ID], inline);
      def(doc, '_frame', el);
      if (!boxed && N.box(doc[ID])) boxed = true;
      // Where it was sent on to is where it is.
      const sent = loaded[3] && at !== null && loaded[3].replace(/#.*$/, '') !== at[0].replace(/#.*$/, '');
      def(doc, '_url', sent ? loaded[3] : at !== null ? at[0] : inline !== null ? 'about:srcdoc' : 'about:blank');
      def(el, '_cdoc', doc);
      frameDocs.set(doc[ID], doc);
      N.framesNew();
      runFrameScripts(doc);
      // Code for an address runs in the empty document that is there.
      if (at !== null && at[1] === 'javascript:') frameGo(doc, viewOf(doc), at[0], document);
    }
    return el._cdoc || null;
  }
  // What a document asks the user with. The script waits for the answer; where there is nobody to give
  // one, the message goes to the console and the page carries on.
  function dialogsOf(doc) {
    // Why a document may not: it is of another origin than the page (as in a sandbox that takes its own
    // from it), or in a sandbox that does not allow it.
    const refused = (kind) => {
      if (farAbove) return `A frame of another origin than the page called ${kind}(), which is not allowed`;
      if (barred(doc, 'modals')) return `Ignored call to '${kind}()'. The document is sandboxed, and the 'allow-modals' keyword is not set.`;
      // The frame it was in is gone.
      return doc !== document && !frameDocs.has(doc[ID]) ? `${kind}() was called in a frame that is gone` : '';
    };
    const ask = (kind, message, value) => {
      const why = refused(kind);
      if (why) { N.log(why, 'error'); return false; }
      const said = N.dialog(kind, message, value, doc !== document);
      if (said === undefined) N.log(`[${kind}] ${message}`);
      return said === undefined ? false : said;
    };
    const text = (v) => (v === undefined ? '' : `${v}`);
    return {
      alert(...a) { ask('alert', a.length ? `${a[0]}` : '', ''); },
      confirm(...a) { return ask('confirm', text(a[0]), '') !== false; },
      prompt(...a) { const said = ask('prompt', text(a[0]), text(a[1])); return said === false ? null : said; },
    };
  }
  // The window of a document in a frame.
  function viewOf(doc) {
    if (doc === document) return g;
    if (doc._view || !frameDocs.has(doc[ID])) return doc._view || null;
    const view = N.world(), el = doc._frame;
    def(doc, '_view', view);
    N.viewOf(view, doc[ID]);
    shared.frameView(doc, view);
    for (const [k, d] of platform) if (!Object.prototype.hasOwnProperty.call(view, k)) Object.defineProperty(view, k, d);
    if (cspOn) cspGuard(view, doc[ID]);
    const at = (u) => N.resolve(String(u), doc[ID]);
    const timer = (fn, ms, args, every) => {
      if (typeof fn !== 'function' && barred(doc, 'scripts')) return 0;
      if (typeof fn !== 'function' && cspOn && !cspAsk('eval', '', null, false, { ownerDocument: doc })) return 0;
      const id = addTimer(typeof fn === 'function' ? () => fn.apply(view, args) : () => N.runIn(view, String(fn), doc._url), ms, [], every);
      timers[timers.length - 1].view = view;
      return id;
    };
    const parent = viewOf(el.ownerDocument) || g;
    const own = {
      window: view, self: view, frames: view, document: doc, parent, top: g.top, frameElement: el, name: el.getAttribute('name') || '', closed: false,
      history: frameHistory(doc, view),
      setTimeout(fn, ms, ...args) { return timer(fn, ms, args, false); },
      setInterval(fn, ms, ...args) { return timer(fn, ms, args, true); },
      requestAnimationFrame(fn) { return timer(() => fn(N.now()), 16, [], false); },
      requestIdleCallback(fn) { const start = N.now(); return timer(() => fn({ didTimeout: false, timeRemaining() { return Math.max(0, 50 - (N.now() - start)); } }), 1, [], false); },
      addEventListener(...a) { return EventTarget.prototype.addEventListener.apply(view, a); },
      removeEventListener(...a) { return EventTarget.prototype.removeEventListener.apply(view, a); },
      dispatchEvent(ev) { return dispatch(view, ev); },
      postMessage(data, origin) {
        const copy = structuredClone(data);
        if (typeof origin === 'object' && origin !== null) origin = origin.targetOrigin;
        const source = N.who() || g;
        if (forHome(origin)) timer(() => dispatch(view, new MessageEvent('message', { data: copy, origin: HOME, source })), 0, [], false);
      },
      scrollTo(x, y) { const to = typeof x === 'object' && x !== null ? x.top : y; if (to !== undefined && frameDocs.has(doc[ID])) frameTo(doc, to); },
      scrollBy(x, y) { if (frameDocs.has(doc[ID])) frameTo(doc, N.docScroll(doc[ID]) + (+(typeof x === 'object' && x !== null ? x.top : y) || 0)); },
      scroll(x, y) { view.scrollTo(x, y); },
      focus() { takeFocus(doc); }, blur() {},
      getSelection() { return doc.getSelection(); },
      stop() { stopLoading(doc); },
      fetch: (input, init) => asking(doc, () => g.fetch(typeof input === 'string' || input instanceof URL ? at(input) : input, init)),
      XMLHttpRequest: class XMLHttpRequest extends g.XMLHttpRequest { open(method, url, ...rest) { super.open(method, at(url), ...rest); } send(body) { return asking(doc, () => super.send(body)); } },
      Request: class Request extends g.Request { constructor(input, init) { super(typeof input === 'string' || input instanceof URL ? at(input) : input, init); } },
      // A worker made in a frame is of the frame: of its address, its policy and its service worker.
      Worker: g.Worker && class Worker extends g.Worker { constructor(address, opts) { if (!arguments.length) super(); else super(at(address), opts, { ownerDocument: doc }); } },
      Image: function Image(w, h) { const i = doc.createElement('img'); if (w !== undefined) i.width = w; if (h !== undefined) i.height = h; return i; },
      Audio: audioFor(doc),
      onload: null, onmessage: null, onhashchange: null, onpopstate: null, onerror: null, onresize: null,
    };
    Object.assign(own, dialogsOf(doc));
    own.customElements = makeRegistry(doc[ID]);
    own.Image.prototype = g.Image.prototype;
    own.Audio.prototype = g.Audio.prototype;
    for (const k in own) def(view, k, own[k]);
    countFrames(view, doc);
    for (const k of ['scrollX', 'pageXOffset']) Object.defineProperty(view, k, { get() { return 0; }, configurable: true });
    for (const k of ['scrollY', 'pageYOffset']) Object.defineProperty(view, k, { get() { return frameDocs.has(doc[ID]) ? N.docScroll(doc[ID]) : 0; }, configurable: true });
    for (const [k, side] of [['innerWidth', 'clientWidth'], ['innerHeight', 'clientHeight'], ['outerWidth', 'clientWidth'], ['outerHeight', 'clientHeight']]) Object.defineProperty(view, k, { get() { return el[side]; }, configurable: true });
    // What is heard from a frame ends with it.
    for (const k of ['AudioContext', 'OfflineAudioContext']) {
      const is = (value) => { Object.defineProperty(view, k, { value, writable: true, configurable: true }); return value; };
      Object.defineProperty(view, k, {
        get() {
          const c = class extends g[k] {
            constructor(...a) {
              if (!frameDocs.has(doc[ID])) fail('InvalidStateError', 'the document of this window is not shown');
              super(...a);
              if (!doc._sounds) def(doc, '_sounds', []);
              doc._sounds.push(new WeakRef(this));
            }
          };
          Object.defineProperty(c, 'name', { value: k, configurable: true });
          return is(c);
        }, set: is, configurable: true,
      });
    }
    nameWindow(view, doc);
    const place = frameLocation(doc, view);
    Object.defineProperty(view, 'location', { get() { return place; }, set(u) { place.href = u; }, configurable: true });
    return view;
  }
  // An address and what it is taken against. A mere fragment in what was written into a frame is of that, and not
  // of the page that it is otherwise taken to be at.
  const partOf = (to, url, doc) => { to = String(to); return to[0] === '#' && /^about:srcdoc/.test(url) ? [url.replace(/#.*$/, '') + to, null] : [to, doc.baseURI]; };
  // Take a frame somewhere: within its page if only the fragment differs, or to another.
  function frameGo(doc, view, to, by, replace) {
    if (boxed && !N.mayGo(doc[ID], false, by && by[ID])) fail('SecurityError', 'This document is in a sandbox that keeps it from sending that window elsewhere');
    const parts = N.urlParse(...partOf(to, doc._url, doc));
    if (parts === null) fail('SyntaxError', 'Invalid URL');
    if (parts[1] === 'javascript:') {
      if (barred(doc, 'scripts')) return;
      // Code in an address is code written in the page: the policy of the frame's document has its say.
      try {
        const code = decodeURIComponent(parts[0].slice(11));
        if (!cspOn || cspAsk('script-attr', code, null, false, { ownerDocument: doc })) N.runIn(view, code, doc._url);
      } catch (e) { report(e); }
      return;
    }
    const old = doc._url, bare = (u) => u.replace(/#.*$/, '');
    if (parts[0].indexOf('#') < 0 || bare(parts[0]) !== bare(old)) {
      const el = doc._frame;
      addTimer(() => { if (el._cdoc === doc) reframe(el, parts[0], replace); }, 0, [], false);
      return;
    }
    placeIn(doc, null, parts[0], replace || old === parts[0]);
    frameFragment(doc, true);
    if (old === parts[0]) return;
    addTimer(() => { dispatch(view, new PopStateEvent('popstate', { state: null })); dispatch(view, new HashChangeEvent('hashchange', { oldURL: old, newURL: parts[0] })); }, 0, [], false);
  }
  function frameLocation(doc, view) {
    const place = { assign(u) { frameGo(doc, view, u); }, replace(u) { frameGo(doc, view, u, undefined, true); }, reload() { const el = doc._frame; if (boxed && !N.mayGo(doc[ID], false)) fail('SecurityError'); addTimer(() => { if (el._cdoc === doc) { unloadFrame(el); loadFrame(el); } }, 0, [], false); }, toString() { return doc._url; } };
    Object.defineProperty(place, 'href', { get() { return doc._url; }, set(u) { frameGo(doc, view, u); }, enumerable: true });
    Object.defineProperty(place, 'origin', { get() { return urlParts(doc._url).origin; }, enumerable: true });
    for (const k of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash']) {
      Object.defineProperty(place, k, {
        get() { const v = urlParts(doc._url)[k]; return v === '#' || v === '?' ? '' : v; },
        set(v) { const u = new URL(doc._url); u[k] = v; frameGo(doc, view, k === 'hash' && !u.hash ? doc._url.replace(/#.*$/, '') + '#' : u.href); },
        enumerable: true,
      });
    }
    return place;
  }
  function frameHistory(doc, view) {
    const el = doc._frame, t = trailOf(el), group = t.list[t.at].group;
    const put = (state, url, replace) => {
      let to = doc._url;
      if (url !== undefined && url !== null) {
        const parts = N.urlParse(String(url), doc.baseURI);
        if (parts === null || (!/^about:/.test(doc._url) && parts[9] !== urlParts(doc._url).origin)) fail('SecurityError');
        to = parts[0];
      }
      placeIn(doc, structuredClone(state), to, replace);
    };
    return {
      get length() { return history.length; }, get state() { const e = t.list[t.at]; return e.group === group && !e.far && e.state !== undefined ? e.state : null; }, scrollRestoration: 'auto',
      pushState(state, title, url) { put(state, url, false); },
      replaceState(state, title, url) { put(state, url, true); },
      go(n) {
        n |= 0;
        if (!n) { view.location.reload(); return; }
        timerOf(view, () => { if (el._cdoc === doc) goBy(n, N.box(doc[ID]) & 1 ? el : null); });
      },
      back() { this.go(-1); }, forward() { this.go(1); },
    };
  }
  // The places a frame has been to. Those of one document are of one group; what is there again has made none yet.
  // An address of null stands for what the frame's element says.
  function trailOf(el, to) {
    if (!el._trail) {
      const at = to !== undefined ? to : el._cdoc ? el._cdoc._url : null;
      def(el, '_trail', { at: 0, list: [{ url: at === null || /^about:srcdoc/.test(at) ? null : at, state: null, group: {} }] });
    }
    return el._trail;
  }
  // A frame is about to go somewhere. Until what it shows is there, that is no place to come back to.
  function stepped(el, to, replace) {
    const t = trailOf(el), e = { url: to !== null && /^about:srcdoc/.test(to) ? null : to, state: null, group: {} };
    if (replace || !el._there || (t.at === 0 && t.list[0].url === 'about:blank')) { t.list[t.at] = e; return; }
    const was = t.at++;
    t.list.splice(t.at); t.list.push(e);
    addPlace(el, was, t.at);
  }
  // A document in a frame is at another address of its own, or has another state there.
  function placeIn(doc, state, to, replace) {
    def(doc, '_url', to);
    const el = doc._frame;
    if (el._cdoc !== doc) return;
    const t = trailOf(el), was = t.at, e = { url: to, state, group: t.list[was].group };
    if (replace) { t.list[was] = e; return; }
    t.list.splice(++t.at); t.list.push(e);
    addPlace(el, was, t.at);
  }
  // Back or on to another place of a frame, as all the page and its frames go.
  function walkFrame(el, to) {
    const t = el._trail, e = t && t.list[to];
    if (!e || to === t.at || !shown(el)) return;
    const from = t.list[t.at], by = to - t.at, doc = el._cdoc;
    t.at = to;
    if (e.group === from.group && farEls.has(el)) { N.farHop(el[ID], by, e.url || '', e.far && e.state || ''); return; }
    if (e.group === from.group && doc) {
      const view = viewOf(doc), old = doc._url;
      def(doc, '_url', e.url === null ? old : e.url);
      dispatch(view, new PopStateEvent('popstate', { state: e.state }));
      if (old !== doc._url && old.replace(/#.*$/, '') === doc._url.replace(/#.*$/, '')) { frameFragment(doc, false); dispatch(view, new HashChangeEvent('hashchange', { oldURL: old, newURL: doc._url })); }
      return;
    }
    // That document is gone: it is loaded again.
    if (e.far && e.state) N.farState(el[ID], e.state);
    unloadFrame(el);
    if (e.url === null) delete el._goto; else def(el, '_goto', e.url);
    loadFrame(el);
  }
  function timerOf(view, fn) { addTimer(fn, 0, [], false); timers[timers.length - 1].view = view; }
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
      oldName(name, true);
      if (/[\t\n\f\r \0>]/.test(name)) fail('InvalidCharacterError');
      publicId = String(publicId); systemId = String(systemId);
      const d = wrap(N.create(10, name + (publicId ? ' PUBLIC "' + publicId + '"' + (systemId ? ' "' + systemId + '"' : '') : systemId ? ' SYSTEM "' + systemId + '"' : '')));
      def(d, '_public', publicId); def(d, '_system', systemId); def(d, '_name', name);
      return this._of ? this._of._own(d) : d;
    }
    createDocument(ns, qname, doctype) {
      if (arguments.length < 2) throw new TypeError('2 arguments required');
      const id = N.create(9, '');
      ns = ns === null || ns === undefined ? '' : String(ns);
      N.beXml(id, ns === HTML_NS ? 'application/xhtml+xml' : ns === SVG_NS ? 'image/svg+xml' : 'application/xml');
      const doc = wrap(id);
      const root = qname !== null && qname !== '' ? doc.createElementNS(ns, qname) : null;
      if (doctype) doc.appendChild(doctype);
      if (root) doc.appendChild(root);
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
    constructor() { super(); return Object.setPrototypeOf(document.implementation.createDocument(null, ''), new.target.prototype); }
    get documentElement() { const c = N.children(this[ID]).find((c) => N.type(c) === 1); return c === undefined ? null : wrap(c); }
    get doctype() { const c = N.children(this[ID]).find((c) => N.type(c) === 10); return c === undefined ? null : wrap(c); }
    get head() { const r = N.query(this[ID], 'html > head', true); return r && r.length ? wrap(r[0]) : null; }
    get body() { const r = N.query(this[ID], 'html > body, html > frameset', true); return r && r.length ? wrap(r[0]) : null; }
    set body(v) { const old = this.body; if (old) old.parentNode.replaceChild(v, old); else this.documentElement.appendChild(v); }
    get rootElement() { const r = this.documentElement; return r && r.namespaceURI === SVG_NS && r.localName === 'svg' ? r : null; }
    // The element that says it: `<title>`, or in a drawing its own.
    _titled() {
      if (!xmlSeen) return this.querySelector('title');
      const root = this.documentElement, svg = !!root && root._ns === SVG_NS;
      const id = svg ? N.children(root[ID]).find((c) => N.name(c) === 'title' && N.ns(c) === SVG_NS) : N.byTagNs(this[ID], HTML_NS, 'title')[0];
      return id === undefined ? null : wrap(id);
    }
    get title() { const t = this._titled(); return t ? N.text(t[ID]).replace(/[\t\n\f\r ]+/g, ' ').trim() : ''; }
    set title(v) {
      const root = this.documentElement;
      if (xmlSeen && root && root._ns !== undefined) {
        if (root._ns !== SVG_NS) return;
        let t = this._titled();
        if (!t) { t = this.createElementNS(SVG_NS, 'title'); root.insertBefore(t, root.firstChild); }
        t.textContent = v;
        return;
      }
      let t = this._titled();
      if (!t) { t = this.createElement('title'); (this.head || this.documentElement).appendChild(t); }
      t.textContent = v;
    }
    get implementation() { if (!this._impl) { def(this, '_impl', new DOMImplementation()); def(this._impl, '_of', this); } return this._impl; }
    get defaultView() { return viewOf(this); }
    get location() { const v = viewOf(this); return v ? v.location : null; }
    set location(v) { const w = viewOf(this); if (w) w.location.href = v; }
    get URL() { return this === document ? N.env('url') : this._url || 'about:blank'; }
    get documentURI() { return this.URL; }
    get compatMode() { return N.env('quirks') ? 'BackCompat' : 'CSS1Compat'; }
    get characterSet() { return this._charset || 'UTF-8'; }
    get charset() { return this.characterSet; }
    get inputEncoding() { return this.characterSet; }
    get contentType() { return this._type || 'text/html'; }
    get referrer() { return ''; }
    get domain() { return opaque ? '' : urlParts(this === document || !/^https?:/.test(this.URL) ? N.env('url') : this.URL).hostname; }
    // To be taken for another host of one's site is no longer to be had; but what could not have been is an error.
    set domain(v) {
      v = lower(String(v));
      const is = this.domain;
      if (opaque || (boxed && N.box(frameDocs.has(this[ID]) ? this[ID] : 0)) || v === '' || (v !== is && !(is.endsWith('.' + v) && v.includes('.')))) fail('SecurityError', 'This document may not take that domain');
    }
    hasStorageAccess() { return Promise.resolve(!N.stranger()); }
    requestStorageAccess() { return N.stranger() ? Promise.reject(new DOMException('What a frame of another site keeps stays apart', 'NotAllowedError')) : Promise.resolve(); }
    get cookie() { if (opaque) notHere('document.cookie'); return this === document || frameDocs.has(this[ID]) ? N.cookies() : ''; }
    set cookie(v) { if (opaque) notHere('document.cookie'); if (this === document || frameDocs.has(this[ID])) N.setCookie(String(v)); }
    get currentScript() { return currentScript; }
    get activeElement() { const el = activeIn(this); return el ? retarget(el, this) : this.body; }
    getSelection() {
      return this === document || frameDocs.has(this[ID]) ? selections.of(this) : null;
    }
    get hidden() { return false; }
    get visibilityState() { return 'visible'; }
    get forms() { return this._col('form'); }
    get images() { return this._col('img'); }
    get links() { return this._col('a[href], area[href]'); }
    get scripts() { return this._col('script'); }
    get anchors() { return this._col('a[name]'); }
    get embeds() { return this._col('embed'); }
    get styleSheets() {
      if (!this._sheets) def(this, '_sheets', live(() => nodes((this._xml ? N.sheetPis(this[ID]) : []).concat(N.query(this[ID], 'style, link[rel~=stylesheet]', false) || [])).filter((e) => { const ns = N.ns(e[ID]); return ns === null || (ns === SVG_NS && N.name(e[ID]) === 'style'); }).map(sheetOf), StyleSheetList.prototype));
      return this._sheets;
    }
    get all() { if (!this._all) def(this, '_all', live(() => nodes(N.query(this[ID], '*', false) || []), HTMLAllCollection.prototype, byName)); return this._all; }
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
        oldName(name, false);
        if (!TAG_RE.test(name)) fail('InvalidCharacterError');
        if (this._xml && this._type !== 'application/xhtml+xml') return this._own(wrap(N.createNs('', null, name)));
        tag = this._xml ? name : lower(name);
        if (!this._xml && goodNames.size < 2000) goodNames.set(name, tag);
      }
      const id = N.create(1, tag);
      const w = Object.create(protoFor[tag] || (tag.includes('-') ? HTMLElement.prototype : HTMLUnknownElement.prototype));
      def(w, ID, id);
      cache.set(id, w);
      if (this !== document) this._own(w);
      if (registries.size && tag.includes('-')) upgrade(w);
      return w;
    }
    _own(n) { if (this !== document) def(n, '_doc', this); return n; }
    createRange() { return new Range(this); }
    createElementNS(ns, qname) {
      qname = String(qname);
      const [space, prefix, local] = split(ns, qname, false);
      if (prefix !== null) prefixSeen = true;
      const el = this._own(wrap(N.createNs(space === HTML_NS ? null : space === null ? '' : space, prefix, local)));
      if (registries.size && space === HTML_NS && local.includes('-')) upgrade(el);
      return el;
    }
    createTextNode(data) { return this._own(wrap(N.create(3, String(data)))); }
    createCDATASection(data) {
      if (!this._xml) fail('NotSupportedError');
      if (String(data).includes(']]>')) fail('InvalidCharacterError');
      const id = N.create(3, String(data));
      N.cdata(id, true);
      return this._own(wrap(id));
    }
    createProcessingInstruction(target, data) {
      target = String(target); data = String(data);
      if (!NAME_RE.test(target) || /[\u00d7\u00f7]/.test(target) || /^\u00b7/.test(target) || data.includes('?>')) fail('InvalidCharacterError');
      return this._own(wrap(N.createPi(target, data)));
    }
    createComment(data) { return this._own(wrap(N.create(8, String(data)))); }
    createDocumentFragment() { return this._own(wrap(N.create(11, ''))); }
    createAttribute(name) { name = String(name); if (!ATTR_RE.test(name)) fail('InvalidCharacterError'); return this._own(new Attr(null, this._xml ? name : lower(name))); }
    createAttributeNS(ns, name) { const [space, prefix, local] = split(ns, name, true); return this._own(new Attr(null, String(name), space, prefix, local)); }
    createEvent(kind) {
      const k = lower(kind);
      const map = { event: Event, events: Event, htmlevents: Event, customevent: CustomEvent, uievent: UIEvent, uievents: UIEvent,
        mouseevent: MouseEvent, mouseevents: MouseEvent, keyboardevent: KeyboardEvent, keyevents: KeyboardEvent, compositionevent: g.CompositionEvent };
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
    getElementById(id) { return wrap(N.byId(this[ID], String(id), false)); }
    getElementsByName(name) { name = String(name); return live(() => nodes(N.query(this[ID], '*', false)).filter((e) => e.getAttribute('name') === name), NodeList.prototype); }
    importNode(n, deep) {
      if (!isNode(n)) throw new TypeError('not a Node');
      if (n.nodeType === 9 || N.type(n[ID]) !== 1 && n instanceof ShadowRoot) fail('NotSupportedError');
      const c = n.cloneNode(deep);
      if (this !== document) this._own(c); else if (c._doc) def(c, '_doc', undefined);
      if (registries.size) for (const id of customIn(c[ID])) upgrade(wrap(id));
      return c;
    }
    adoptNode(n) {
      if (!isNode(n)) throw new TypeError('not a Node');
      if (n.nodeType === 9) fail('NotSupportedError');
      if (n instanceof ShadowRoot) fail('HierarchyRequestError');
      if (n instanceof Attr) { if (n._owner) n._owner.removeAttributeNode(n); } else remove(n);
      if (n._doc !== (this === document ? undefined : this)) def(n, '_doc', this === document ? undefined : this);
      return n;
    }
    hasFocus() { return N.env('focused') && (this === document || (frameDocs.has(this[ID]) && (focusDoc === this || activeIn(this) !== null))); }
    write(...parts) {
      if (this._xml) fail('InvalidStateError', 'a document of XML cannot be written to');
      if (aborted && this === document) return;
      // What a script in a frame writes while the frame is being read lands after the script.
      const by = currentScript;
      if (this._buf === undefined && this._waiting && by && by.parentNode && by.ownerDocument === this) {
        if (writeFor !== by) { writeFor = by; writeRef = by.nextSibling; }
        const ref = writeRef && writeRef.parentNode === by.parentNode ? writeRef[ID] : null;
        for (const c of N.children(N.parse(parts.join('')))) N.insert(by.parentNode[ID], c, ref);
        ver++;
        return;
      }
      // A document that is open, or one in a frame that has finished loading, is replaced by what is written.
      if (this._buf !== undefined || this !== document) {
        if (this._buf === undefined) this.open();
        this._buf += parts.join('');
        N.parseDoc(this[ID], this._buf); ver++;
        // The markup is read again from its beginning: the scripts in it that have run do not run again.
        if (this._seen) for (const id of (N.query(this[ID], 'script', false) || []).slice(0, this._seen)) def(wrap(id), '_ran', true);
        // Pages forget to close what they wrote: its scripts run once the writing script is done. The
        // document stays open all the same, and what is written later is added to it.
        const wrote = (this._wrote || 0) + 1; def(this, '_wrote', wrote); def(this, '_idle', false);
        addTimer(() => {
          if (this._wrote !== wrote || this._buf === undefined) return;
          const buf = this._buf, seen = (N.query(this[ID], 'script', false) || []).length;
          // While its scripts run the document is being read: what they write lands after them.
          delete this._buf;
          runFrameScripts(this);
          if (this._wrote === wrote && this._buf === undefined && frameDocs.has(this[ID])) { def(this, '_buf', buf); def(this, '_seen', seen); def(this, '_idle', true); }
        }, 0, [], false);
        return;
      }
      const frag = wrap(N.parse(parts.join('')));
      if (cspOn) for (const id of N.query(frag[ID], 'script', false) || []) def(wrap(id), '_written', true);
      // While the page's own scripts run, written markup lands where the parser was: after the script.
      const s = booted ? null : currentScript;
      if (s && s.parentNode) {
        if (writeFor !== s) { writeFor = s; writeRef = s.nextSibling; }
        insert(s.parentNode, frag, writeRef && writeRef.parentNode === s.parentNode ? writeRef : null);
      } else if (this.body) insert(this.body, frag, null);
    }
    writeln(...parts) { this.write(...parts, '\n'); }
    open() {
      if (this._xml) fail('InvalidStateError', 'a document of XML cannot be opened');
      if (this === document && (!booted || aborted)) return this;
      def(this, '_buf', ''); def(this, '_seen', 0); def(this, '_idle', false); def(this, '_wrote', (this._wrote || 0) + 1);
      for (const c of N.children(this[ID])) { removing(c); N.remove(c); }
      ver++;
      return this;
    }
    close() {
      if (this._xml) fail('InvalidStateError');
      if (this._buf === undefined) return;
      delete this._buf;
      // Nothing was written since its scripts ran by themselves: there is nothing more to do.
      if (this._idle) { def(this, '_idle', false); return; }
      runFrameScripts(this);
    }
  }
  mixin(Document, ParentNode, ParentMethods);
  class HTMLDocument extends Document {}
  class XMLDocument extends Document {}
  for (const type in handlerProps) Object.defineProperty(Document.prototype, 'on' + type, handlerProps[type]);
  const document = wrap(0);
  if (!document._xml) Object.setPrototypeOf(document, HTMLDocument.prototype);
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
  // The developer tools' end in the page (devtools/dev.js), brought in when somebody first looks:
  // what is said is then handed over as it is, to be opened, as well as in words.
  let dev;
  const devtools = g.__dev = () => {
    if (dev === undefined) { const src = N.env('dev'); if (src) dev = realEval(src)({ wrap, isNode, ID, show, log: N.log, splitRules, eval: realEval, told, setTold: (f) => { told = f; } }); }
    return dev;
  };
  let groups = 0;
  const say = (k, a) => { const d = devtools(); N.log('  '.repeat(groups) + a.map((v) => show(v, 0)).join(' '), k, d ? d.said(a, groups) : undefined); };
  for (const k of ['log', 'info', 'warn', 'error', 'debug']) console[k] = (...a) => say(k, a);
  // What the developer tools' console shows a value as, until the tools themselves say.
  let told = (v) => (typeof v === 'string' ? JSON.stringify(v) : show(v, 0));
  g.__inspect = (v) => told(v);
  const counts = new Map(), clocks = new Map();
  const label = (l) => (l === undefined ? 'default' : String(l));
  // A table in words: a row for each thing, a column for each of the names they have.
  const table = (rows, cols) => {
    if (rows === null || typeof rows !== 'object') return show(rows, 0);
    const keys = Object.keys(rows), heads = [], cell = (v) => (typeof v === 'string' ? v : show(v, 1));
    const whole = (r) => r !== null && typeof r === 'object';
    for (const k of keys) if (whole(rows[k])) for (const c of Object.keys(rows[k])) if (!heads.includes(c) && (!cols || cols.includes(c))) heads.push(c);
    const plain = keys.some((k) => !whole(rows[k]));
    const grid = [['(index)', ...heads, ...(plain ? ['Value'] : [])]];
    for (const k of keys) { const r = rows[k]; grid.push([k, ...heads.map((c) => (whole(r) && c in r ? cell(r[c]) : '')), ...(plain ? [whole(r) ? '' : cell(r)] : [])]); }
    const w = grid[0].map((_, i) => Math.min(40, Math.max(...grid.map((r) => r[i].length))));
    const row = (r) => r.map((c, i) => (c.length > w[i] ? c.slice(0, w[i] - 1) + '\u2026' : c.padEnd(w[i]))).join(' | ');
    return [row(grid[0]), w.map((n) => '-'.repeat(n)).join('-+-'), ...grid.slice(1).map(row)].join('\n');
  };
  console.trace = (...a) => say('log', [...(a.length ? a : ['console.trace']), '\n' + String(new Error().stack || '').split('\n').filter((l) => /^\s*at /.test(l) && !/dom\.js:\d+/.test(l)).join('\n')]);
  console.group = console.groupCollapsed = (...a) => { if (a.length) say('log', a); groups++; };
  console.groupEnd = () => { if (groups) groups--; };
  console.count = (l) => { l = label(l); counts.set(l, (counts.get(l) || 0) + 1); say('log', [l + ': ' + counts.get(l)]); };
  console.countReset = (l) => { counts.delete(label(l)); };
  console.time = (l) => { clocks.set(label(l), N.now()); };
  console.timeLog = (l, ...a) => { const t = clocks.get(label(l)); if (t === undefined) say('warn', ["Timer '" + label(l) + "' does not exist"]); else say('log', [label(l) + ': ' + (N.now() - t).toFixed(1) + ' ms', ...a]); };
  console.timeEnd = (l) => { console.timeLog(l); clocks.delete(label(l)); };
  console.dir = console.dirxml = (v) => say('log', [v]);
  console.table = (rows, cols) => say('log', [table(rows, cols)]);
  console.clear = () => { N.log('', 'dev:clear'); };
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
  // What has arrived from the network, waiting for it if asked to.
  function arrive(wait) {
    if (farTake()) return true;
    const got = N.arrived(wait);
    if (got === null) return false;
    // A frame of another origin has something to tell.
    if (got === 0) { farTake(); return true; }
    if (got === true) { checkImages(); return true; }
    if (got.length === 4) { if (hear) try { hear(...got); } catch (e) { report(e); } return true; }
    if (got.length === 5) { const s = sockets.get(got[0]); if (s) try { s._heard(got); } catch (e) { report(e); } return true; }
    const then = requests.get(got[0]);
    requests.delete(got[0]);
    lastStep = got[1] ? got[1][3] : 'a failed request';
    if (then) try { then(got[1]); } catch (e) { report(e); }
    return true;
  }
  const requests = new Map(), sockets = new Map();
  // The XMLHttpRequests under way, each with the document it was made for, and the streams of events.
  const sending = new Map(), sources = new Map();
  let hear = null;
  // Called when a task is over.
  let ended = () => {};
  // What the last step was, for the trace.
  let lastStep = '';
  g.__lastStep = () => String(lastStep).slice(0, 200);
  // Do the next thing there is to do; answers the time by the virtual clock, or false if there is nothing.
  g.__tick = function () {
    if (cspOn && !cspDue) cspFlush();
    // The network takes no time at all by the virtual clock.
    const busy = N.busy();
    if (busy && (arrive(0) || (busy === 2 && !timers.some((t) => t.at <= vnow) && arrive(35000)))) return vnow;
    // What is heard takes the time it takes.
    if (busy === 4 && vnow < VIRTUAL_LIMIT) {
      const next = timers.reduce((m, t) => Math.min(m, t.at), Infinity), was = N.now();
      if (next > vnow) {
        arrive(Math.min(next - vnow, 250));
        vnow = Math.min(next, vnow + Math.max(1, N.now() - was));
        return vnow;
      }
    }
    if (!timers.length) return false;
    let best = 0;
    for (let i = 1; i < timers.length; i++) if (timers[i].at < timers[best].at || (timers[i].at === timers[best].at && timers[i].seq < timers[best].seq)) best = i;
    const t = timers[best];
    lastStep = t.fn;
    if (t.at > VIRTUAL_LIMIT) return false;
    vnow = Math.max(vnow, t.at);
    if (t.every >= 0) { t.at = vnow + t.every; t.seq = seq++; } else timers.splice(best, 1);
    try {
      if (typeof t.fn === 'function') t.fn.apply(g, t.args); else realEval(String(t.fn));
    } catch (e) { report(e, t.view); }
    N.jobs();
    ended();
    return vnow;
  };
  g.__goLive = function () {
    const now = N.now();
    for (const t of timers) t.at = now + Math.max(0, t.at - vnow);
    vnow = now; real = true;
  };
  // Run due timers for a few milliseconds; answer the wait until the next one, or -1 if none is queued.
  // Something was thrown, or a promise rejected, with nobody to see to it.
  g.__uncaught = function (promise, reason) {
    if (!promise) return report(reason);
    const ev = new g.PromiseRejectionEvent('unhandledrejection', { promise, reason, cancelable: true });
    ev.isTrusted = true;
    if (dispatch(g, ev) === false || ev.defaultPrevented) return;
    const text = reason && reason.message !== undefined ? (reason.name || 'Error') + ': ' + reason.message : String(reason);
    const stack = reason && typeof reason.stack === 'string' ? reason.stack : '';
    console.error('Uncaught (in promise) ' + (stack.includes(text) ? stack : text + (stack && '\n' + stack)));
  };
  g.__pump = function () {
    if (cspOn && !cspDue) cspFlush();
    const began = N.now();
    for (;;) {
      // What promises have to do comes before the next thing to happen.
      while (N.now() - began <= 8 && arrive(0)) N.jobs();
      const most = [-1, 25, 8, 200, 25][N.busy()];
      if (!timers.length) return most;
      let best = 0;
      for (let i = 1; i < timers.length; i++) if (timers[i].at < timers[best].at || (timers[i].at === timers[best].at && timers[i].seq < timers[best].seq)) best = i;
      const t = timers[best], now = N.now();
      if (t.at > now) return most < 0 ? t.at - now : Math.min(most, t.at - now);
      if (now - began > 8) return 0;
      vnow = now;
      if (t.every >= 0) { t.at = now + t.every; t.seq = seq++; } else timers.splice(best, 1);
      try {
        if (typeof t.fn === 'function') t.fn.apply(g, t.args); else realEval(String(t.fn));
      } catch (e) { report(e); }
      N.jobs();
      ended();
    }
  };
  Object.defineProperty(Document.prototype, 'adoptedStyleSheets', adopting);
  // What an input method is putting together: where, its words, and what the field holds with them.
  let composing = null;
  const composes = () => composing !== null && (composing.lives ? composing.lives() : composing.el.isConnected && N.value(composing.el[ID]) === composing.value);
  const composed = () => composition('compositionend', composing.el, composing.data);
  // Tell of it. In what is edited, `lives` says whether it is still there.
  function composition(kind, el, data, lives = null) {
    if (kind === 'compositiondrop') { composing = null; return; }
    if (kind === 'compositionend') { if (!composing || composing.el !== el) return; composing = null; } else composing = { el, data, lives, value: lives ? '' : N.value(el[ID]) };
    const ev = new CompositionEvent(kind, { bubbles: true, cancelable: true, composed: true, view: homeView(el), data });
    ev.isTrusted = true;
    dispatch(el, ev);
  }
  const KEY_CODES = { Enter: 13, Escape: 27, ' ': 32, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Backspace: 8, Tab: 9, Delete: 46, PageUp: 33, PageDown: 34, End: 35, Home: 36, ContextMenu: 93, F10: 121, Process: 229 };
  // Input from the window. Answers false when the page cancelled the default action.
  let overEl = null;
  const switchedOff = (el) => { for (let n = el; n && n.nodeType === 1; n = n.parentNode) if (/^(button|input|select|textarea)$/.test(n.localName) && n.disabled) return true; return false; };
  const focusable = (el) => el.isConnected && !el.disabled && (el.tabIndex >= 0 || el.hasAttribute('tabindex') || N.edHost(el[ID]) === el[ID] || el.localName === 'iframe') && !(el.localName === 'a' && !el.hasAttribute('href') && !el.hasAttribute('tabindex'));
  // The document that the keys go to where no element of it has them. `document._active` is the one element
  // that has them, in whichever document of the page that is.
  let focusDoc = document;
  // What has the focus as a document sees it: one of its elements, or its frame that holds the one that has it.
  function activeIn(doc) {
    let el = document._active || null, d = el ? el.ownerDocument : focusDoc;
    while (d !== doc) {
      if (d === document || !frameDocs.has(d[ID])) return null;
      el = d._frame; d = el.ownerDocument;
    }
    return el;
  }
  // `focus()` of a window: its document gets the keys, unless they are in it already.
  function takeFocus(doc) { if (frameDocs.has(doc[ID]) && focusDoc !== doc && activeIn(doc) === null) moveFocus(null, doc); }
  // Move the focus, telling the element that loses it and the one that gets it, and their windows if
  // those differ. Without an element it goes to the document `home`.
  function moveFocus(el, home) {
    let by = null;
    // The frame itself has it when its document has.
    if (el && el._cdoc && frameDocs.has(el._cdoc[ID])) { by = el; home = el._cdoc; el = null; }
    home = el ? el.ownerDocument : home || document;
    const old = document._active || null, was = focusDoc;
    if (old === el && was === home) return;
    if (composing && old !== el && composing.el === old) { if (composes()) composed(); else composing = null; }
    document._active = el; focusDoc = home;
    N.focus(el ? el[ID] : null, home[ID]);
    const field = el && activeField(el.ownerDocument);
    if (field) {
      // The selection of the document goes to where the field is, and what is selected in it counts.
      const at = N.parent(field[ID]), doc = field.ownerDocument;
      if (at !== null) { const i = N.children(at).indexOf(field[ID]); N.pick(doc[ID], at, i, at, i); }
      selections.field(field, false);
    } else if (el && N.edHost(el[ID]) === el[ID]) selections.enter(el);
    const near = was === home, view = (d) => (d === document ? g : d._view || null);
    const tell = (at, type, other, bubbles) => dispatch(at, new FocusEvent(type, { bubbles, composed: true, view: view(at.ownerDocument) || g, relatedTarget: near ? other : null }));
    if (old && old.isConnected) { tell(old, 'blur', el, false); tell(old, 'focusout', el, true); }
    // A page of another origin in a frame has a window of its own, and this one has the keys no more.
    const from = old && farEls.has(old) ? null : view(was), to = el && farEls.has(el) ? null : view(home);
    if (from !== to) {
      if (from) dispatch(from, new FocusEvent('blur', { view: from }));
      if (to) dispatch(to, new FocusEvent('focus', { view: to }));
    }
    if (el && document._active === el) { tell(el, 'focus', old, false); tell(el, 'focusin', old, true); }
    else if (by && focusDoc === home) tell(by, 'focus', null, false);
  }
  // The user, or a click, changed a control.
  function changed(el) {
    for (const e of [new Event('input', { bubbles: true, composed: true }), new Event('change', { bubbles: true })]) { e.isTrusted = true; dispatch(el, e); }
  }
  // A click: checkboxes and radio buttons change state before the event, and go back if it is cancelled.
  function ticking(el, click) {
    const kind = el.localName === 'input' ? el.type : '', box = kind === 'checkbox', was = box || kind === 'radio' ? el.checked : null, mixed = el._indeterminate;
    const other = was === false && !box ? N.ticked(el[ID]) : null;
    if (was !== null) { el.checked = !box || !was; if (box) def(el, '_indeterminate', false); }
    if (!click()) {
      if (was !== null) { el.checked = was; def(el, '_indeterminate', !!mixed); }
      if (other !== null) wrap(other).checked = true;
      return false;
    }
    if (was !== null && was !== el.checked && el.isConnected) changed(el);
    activate(el);
    return true;
  }
  function submitForm(form, by) {
    if (!form.isConnected) return;
    if (barred(form.ownerDocument, 'forms')) { sendForm(form, by); return; }
    // The PDF viewer asked for a password: what it opens takes the place of the page that asked.
    if (form.hasAttribute('data-swish-pdf')) {
      const word = form.querySelector('input'), html = word && N.pdfOpen(+form.getAttribute('data-swish-pdf'), word.value);
      if (html) { const doc = form.ownerDocument; doc.open(); doc.write(html); doc.close(); }
      return;
    }
    if (!form.hasAttribute('novalidate') && !(by && by.hasAttribute('formnovalidate'))) {
      if (!sound(Array.from(form.elements), true)) return;
    }
    if (!dispatch(form, new SubmitEvent('submit', { bubbles: true, cancelable: true, submitter: by }))) return;
    const how = lower((by && by.getAttribute('formmethod')) || form.getAttribute('method') || '');
    const box = how === 'dialog' ? up(form, 'dialog') : null;
    if (box) box.close(by ? by.value : undefined); else sendForm(form, by);
  }
  // Send a form where its target says: a frame, the page around this one, or the document it is in.
  function sendForm(form, by) {
    if (!form.isConnected || gathering.has(form)) return;
    const doc = form.ownerDocument;
    if (barred(doc, 'forms')) { console.error("Blocked form submission: the form's frame is sandboxed, and the 'allow-forms' keyword is not set."); return; }
    const say = (name) => { const over = by ? by.getAttribute('form' + name) : null; return over !== null ? over : form.getAttribute(name); };
    const data = new FormData();
    let pairs = null, kind = null, whole = '';
    if (data._from(form, by)) {
      const line = (t) => t.replace(/\r\n|\r|\n/g, '\r\n');
      pairs = new URLSearchParams(data._list.map(([k, v]) => [line(k), v instanceof Blob ? v.name : line(v)])).toString();
      if (lower(say('enctype') || '') === 'multipart/form-data') { const [bytes, type] = encodeBody(data); kind = type; whole = toByteString(bytes); }
    }
    if (!form.isConnected) return;
    const { into, far, above, top } = whither(doc, say('target'));
    if (!into && !far && !above && frameDocs.has(doc[ID]) && boxed && !N.mayGo(0, false, doc[ID])) return;
    const to = N.submit(form[ID], by ? by[ID] : null, pairs, kind, whole, !!(into || far || above));
    if (to === null) return;
    try {
      if (far) farGo(far, to, doc[ID]); else if (above) farAway(to, wayUp(top), doc[ID]);
      else if (into !== doc) frameGo(into, viewOf(into), to, doc);
      else { const el = doc._frame; addTimer(() => { if (el._cdoc === doc) reframe(el, to); }, 0, [], false); }
    } catch (e) { report(e, viewOf(doc)); }
  }
  // What a target names, seen from a document: the document of a frame, a frame of another origin, or
  // a page around this one. None of these is the page itself.
  function whither(doc, to) {
    if (to === null) { const b = doc.querySelector('base[target]'); to = b ? b.getAttribute('target') : ''; }
    const own = frameDocs.has(doc[ID]) ? doc : null;
    let into = !to || /^_self$/i.test(to) ? own : null;
    if (/^_parent$/i.test(to) && own) { const p = own._frame.ownerDocument; into = frameDocs.has(p[ID]) ? p : null; }
    else if (to && to[0] !== '_') into = [...frameDocs.values()].find((d) => d._frame.getAttribute('name') === to) || null;
    // A frame of another origin is sent there by name too; and from inside one, the pages around it are.
    const far = !into && to && to[0] !== '_' ? [...farEls].find((f) => f.getAttribute('name') === to) : undefined;
    const top = /^_top$/i.test(to);
    return { into, far, above: !into && !far && !!farAbove && (top || (/^_parent$/i.test(to) && !own)), top, other: !into && !far && (own || farAbove) && to && !/^_(self|top|parent)$/i.test(to) };
  }
  // Links go where their target says: a frame, or the document they are in.
  function follow(a) {
    const doc = a.ownerDocument;
    // A link marked download keeps what it points at, if that is the page's own or of its making.
    if (a.hasAttribute('download')) {
      const at = N.urlParse(a.href, null);
      if (at !== null && barred(doc, 'downloads')) { console.error("Download is disallowed: the frame is sandboxed, and the 'allow-downloads' keyword is not set."); return; }
      if (at !== null && (/^(blob|data):$/.test(at[1]) || (!opaque && at[9] === HOME))) { N.keep(a.href, a.getAttribute('download')); return; }
    }
    const { into, far, above, top, other } = whither(doc, a.getAttribute('target'));
    const href = /^about:srcdoc/.test(doc.URL) && /^\s*#/.test(a.getAttribute('href') || '') ? a.getAttribute('href').trim() : a.href;
    try {
      if (far) { farGo(far, href, doc[ID]); return; }
      if (above) { farAway(href, wayUp(top), doc[ID]); return; }
      // What a frame would have in a window that there is not gets a tab, and not the place of the page.
      if (other) {
        if (!N.openTab(href, doc[ID])) console.error('Refused to open ' + href + ' in a new tab: the user has not just acted on the frame, or its sandbox does not allow it');
        return;
      }
      if (into) frameGo(into, viewOf(into), href, doc); else goTo(href, false, doc);
    } catch (e) { report(e, viewOf(doc)); }
  }
  // What a click on an element does once its events have had their say.
  function activate(el) {
    if (el.localName === 'input' && /^(color|file)$/.test(el.type)) { if (!el.disabled) N.openPicker(el[ID]); return; }
    const act = N.activation(el[ID]);
    if (!act) return;
    const on = wrap(act[1]);
    if (act[0] === 'link') follow(on);
    else if (act[0] === 'submit') submitForm(on, act[2] === null ? null : wrap(act[2]));
    else if (act[0] === 'reset') on.reset();
    else if (act[0] === 'control') on.click();
    else if (act[0] === 'toggle') { const was = on.hasAttribute('open'); on.toggleAttribute('open'); toggled(on, was); }
  }
  // A <details> was opened or closed, and hears of it a moment later.
  function toggled(el, was) { const ev = new Event('toggle'); ev.oldState = was ? 'open' : 'closed'; ev.newState = was ? 'closed' : 'open'; addTimer(() => dispatch(el, ev), 0, [], false); }
  g.__input = function (kind, id, x, y, detail, mods) {
    const trusted = (ev) => { ev.isTrusted = true; return ev; };
    if (kind === 'scroll' && id !== null) { scrolledPart(wrap(id)); return true; }
    if (kind === 'resize' && id !== null) { const view = wrap(id)._view; if (view) dispatch(view, trusted(new Event('resize'))); return true; }
    if (kind === 'scroll') {
      g.scrollY = g.pageYOffset = y; g.scrollX = g.pageXOffset = x;
      dispatch(document, trusted(new Event('scroll', { bubbles: true })));
      return true;
    }
    if (kind === 'resize') {
      g.innerWidth = g.outerWidth = x; g.innerHeight = g.outerHeight = y; g.devicePixelRatio = N.env('scale');
      dispatch(g, trusted(new Event('resize')));
      for (const l of mediaLists.slice()) {
        const now = l.matches;
        if (now !== l._was) { l._was = now; const ev = new Event('change'); ev.matches = now; ev.media = l.media; dispatch(l, trusted(ev)); }
      }
      return true;
    }
    const held = { shiftKey: !!(mods & 1), ctrlKey: !!(mods & 2), altKey: !!(mods & 4), metaKey: false };
    if (kind === 'keydown' || kind === 'keyup' || kind === 'keypress') {
      const key = String(detail);
      const code = key.length === 1 ? (/[a-z]/i.test(key) ? 'Key' + key.toUpperCase() : /\d/.test(key) ? 'Digit' + key : key === ' ' ? 'Space' : '') : key === 'Process' ? '' : key;
      const keyCode = KEY_CODES[key] || (key.length === 1 ? (kind === 'keypress' ? key : key.toUpperCase()).charCodeAt(0) : 0);
      const on = document._active || focusDoc.body || focusDoc;
      const ev = trusted(new KeyboardEvent(kind, Object.assign({ bubbles: true, cancelable: true, view: homeView(on), key, code, keyCode, isComposing: composes() }, held)));
      ev.which = ev.charCode = keyCode;
      if (kind !== 'keypress') ev.charCode = 0;
      return dispatch(on, ev);
    }
    if (kind === 'pick') { selections.told(id, detail); return true; }
    if (kind === 'selectstart') return dispatch(id === null ? document : wrap(id), trusted(new Event('selectstart', { bubbles: true, cancelable: true, composed: true })));
    if (kind === 'copy' || kind === 'cut' || kind === 'paste') return selections.clip(kind, id);
    if (kind === 'edit') { const at = detail.indexOf(':'); ver++; selections.edit(wrap(id), detail.slice(0, at), detail.slice(at + 1) || null); return true; }
    if (kind === 'canundo') return selections.editor().canUndo(wrap(N.pickedHand()), detail === 'redo');
    if (kind === 'reframe') {
      // Where it has gone since, not where its element would have it.
      const frame = wrap(id), doc = frame._cdoc, at = doc && doc._url;
      unloadFrame(frame);
      if (at && !/^about:/.test(at)) def(frame, '_goto', at);
      loadFrame(frame);
      return true;
    }
    if (kind === 'reveal') { selections.reveal(wrap(id)); return true; }
    if (kind === 'window') { dispatch(g, trusted(new FocusEvent(detail, { view: g }))); return true; }
    if (kind === 'focus') { moveFocus(id === null ? null : wrap(id), detail ? wrap(+detail) : document); return true; }
    if (kind.startsWith('composition')) { ver++; composition(kind, wrap(id), detail); return true; }
    if ((kind === 'beforeinput' || kind === 'input') && detail.startsWith('insertCompositionText:')) {
      const data = detail.slice(22);
      ver++;
      if (kind === 'input' && composing) composing.value = N.value(id);
      dispatch(wrap(id), trusted(new InputEvent(kind, { bubbles: true, composed: true, view: homeView(wrap(id)), inputType: 'insertCompositionText', data: data || (kind === 'input' ? null : ''), isComposing: true })));
      return true;
    }
    if (kind === 'beforeinput' || kind === 'input' || kind === 'change') {
      const at = detail.indexOf(':');
      ver++;
      // Only typing has more to tell than that there is another value.
      if (kind === 'input' && at < 0) return dispatch(wrap(id), trusted(new Event('input', { bubbles: true, composed: true })));
      return dispatch(wrap(id), trusted(kind === 'change' ? new Event('change', { bubbles: true }) : new InputEvent(kind, { bubbles: true, cancelable: kind === 'beforeinput', view: homeView(wrap(id)), inputType: at < 0 ? '' : detail.slice(0, at), data: at < 0 || at === detail.length - 1 ? null : detail.slice(at + 1) })));
    }
    if (kind === 'cancel') return dispatch(wrap(id), trusted(new Event('cancel', { bubbles: true })));
    if (kind === 'submit') { submitForm(wrap(id), null); return true; }
    if (/^(transition|animation)/.test(kind)) {
      const at = detail.indexOf(':'), elapsedTime = +detail.slice(0, at), name = detail.slice(at + 1), el = wrap(id);
      if (el.isConnected) dispatch(el, trusted(kind[0] === 't' ? new TransitionEvent(kind, { bubbles: true, propertyName: name, elapsedTime }) : new AnimationEvent(kind, { bubbles: true, animationName: name, elapsedTime })));
      return true;
    }
    const target = id === null ? document.documentElement : wrap(id);
    if (!target) return true;
    // Text nodes are not event targets: the event goes to the element that holds them.
    let on = target[ID];
    while (on !== null && N.type(on) !== 1) on = N.up(on);
    const el = on === null ? document.documentElement : wrap(on);
    const other = /^(other|aux|contextmenu)/.test(kind), down = /^(mouse|other)down$/.test(kind) || (kind === 'mousemove' && detail === 'down');
    const init = Object.assign({ bubbles: true, cancelable: true, composed: true, view: homeView(el), clientX: x, clientY: y - g.scrollY, screenX: x, screenY: y - g.scrollY, detail: kind === 'mousemove' ? 0 : +detail || 1, button: other && detail !== 'key' ? 2 : 0, buttons: !down ? 0 : other ? 2 : 1 }, held);
    const make = (C, type, more) => { const ev = trusted(new C(type, Object.assign({}, init, C === PointerEvent ? { pointerId: 1, pointerType: 'mouse', isPrimary: true, pressure: down ? 0.5 : 0 } : null, more))); ev.pageX = x; ev.pageY = init.clientY + goneY(el); ev.x = init.clientX; ev.y = init.clientY; return ev; };
    if (kind === 'mousemove') {
      const old = overEl && overEl.isConnected ? overEl : null;
      if (old !== el) {
        overEl = el;
        const chain = (n) => { const out = []; for (let id = n ? n[ID] : null; id !== null; id = N.up(id)) if (N.type(id) === 1) out.push(wrap(id)); return out; };
        const from = chain(old), to = chain(el);
        for (const [C, p] of [[PointerEvent, 'pointer'], [MouseEvent, 'mouse']]) {
          if (old) dispatch(old, make(C, p + 'out', { relatedTarget: el }));
          for (const n of from) if (!to.includes(n)) dispatch(n, make(C, p + 'leave', { bubbles: false, cancelable: false, relatedTarget: el }));
          dispatch(el, make(C, p + 'over', { relatedTarget: old }));
          for (const n of to.reverse()) if (!from.includes(n)) dispatch(n, make(C, p + 'enter', { bubbles: false, cancelable: false, relatedTarget: old }));
        }
      }
      dispatch(el, make(PointerEvent, 'pointermove'));
      return dispatch(el, make(MouseEvent, 'mousemove'));
    }
    if (kind === 'otherdown' || kind === 'otherup') {
      dispatch(el, make(PointerEvent, 'pointer' + kind.slice(5)));
      return dispatch(el, make(MouseEvent, 'mouse' + kind.slice(5)));
    }
    if (other) {
      if (kind === 'auxclick' && switchedOff(el)) return false;
      // As with a click, only what pointed is told of it, and nothing if that was a key.
      return dispatch(el, make(PointerEvent, kind, Object.assign({ isPrimary: false, pressure: 0, detail: kind === 'auxclick' ? 1 : 0 }, detail === 'key' ? { pointerId: -1, pointerType: '' } : null)));
    }
    if (/^dr/.test(kind)) return selections.drag(kind === 'drop' ? JSON.parse(detail) : null, (key) => pickedFile(JSON.parse(N.files(null, String(key)))[0]), (dataTransfer) => dispatch(el, make(g.DragEvent, kind, { cancelable: kind !== 'dragleave', detail: 0, dataTransfer })));
    if (kind === 'wheel') return dispatch(el, make(WheelEvent, 'wheel', { deltaY: +detail, detail: 0 }));
    if (kind !== 'click') {
      if (kind === 'mousedown') dispatch(el, make(PointerEvent, 'pointerdown'));
      if (kind === 'mouseup') dispatch(el, make(PointerEvent, 'pointerup'));
      return dispatch(el, make(MouseEvent, kind));
    }
    if (switchedOff(el)) return false;
    return ticking(el, () => dispatch(el, make(PointerEvent, 'click')));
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
          // Two dollar signs are one that stands for itself, whatever comes after it.
          return String(messages[key].message || '').replace(/\$\$|\$(\d)/g, (m, n) => (n === undefined ? '$' : subs[n - 1] === undefined ? '' : subs[n - 1]));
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
  // One that has run does not run again, and nor do its copies. (A worker's module is in no element.)
  const begun = (id) => { const el = wrap(id); if (el && !el._ran) def(el, '_ran', true); return el; };
  g.__setCurrentScript = function (id) { currentScript = id === null ? null : begun(id); };
  g.__scriptDone = function (id, ok) { dispatch(wrap(id), new Event(ok ? 'load' : 'error')); };
  g.__runModule = function (id, code, url) { runModule(begun(id), code, url); };
  const documentRead = g.__documentRead = function () {
    if (cspOn) cspFlush();
    if (document.readyState !== 'loading') return;
    document.readyState = 'interactive';
    dispatch(document, new Event('readystatechange'));
  };
  g.__fireLoad = function () {
    if (unloaded) return;
    documentRead();
    booted = true;
    dispatch(document, new Event('DOMContentLoaded', { bubbles: true }));
    if (unloaded) return;
    for (const id of N.query(0, 'audio', false) || []) mediaTouched(wrap(id));
    const pictures = (N.query(0, 'img', false) || []).map(wrap);
    for (const el of pictures) if (N.image(el[ID])[0]) awaited.add(el);
    N.settleImages();
    checkImages();
    // The page is there when its frames are; one that never ends does not hold it up for ever.
    let left = 1, done = false;
    const complete = () => {
      if (done || unloaded || N.env('halted')) return;
      done = true;
      N.loaded();
      document.readyState = 'complete';
      dispatch(document, new Event('readystatechange'));
      const body = document.body;
      if (typeof g.onload !== 'function' && body) {
        const src = N.getAttr(body[ID], 'onload');
        if (src !== null) { try { g.onload = compile(body, src); } catch (e) { report(e); } }
      }
      dispatch(g, new Event('load'));
      dispatch(g, new Event('pageshow'));
    };
    const one = () => { if (--left === 0) complete(); };
    for (const f of N.query(0, 'iframe, object, embed', false) || []) {
      const el = wrap(f);
      if (el._ran || !framed(el)) continue;
      def(el, '_ran', true);
      left++;
      try {
        const d = frameDocument(el), told = () => { def(el, '_there', true); if ((d || el.localName === 'iframe') && !unloaded && !hushed(d)) dispatch(el, new Event('load')); one(); };
        if (d) whenRead(d, told); else if (farEls.has(el) && el._farLoad) el._farLoad.push(told); else told();
      } catch (e) { report(e); one(); }
    }
    one();
    if (!done) addTimer(complete, 10000, [], false);
  };
  let href = N.env('url');
  const loc = urlParts(href);
  // Is the page itself to go somewhere for a frame in it whose sandbox does not allow that?
  function outward(by) { if (boxed && !N.mayGo(0, false, by && by[ID])) fail('SecurityError', 'This document is in a sandbox that keeps it from sending the page around it elsewhere'); }
  const location = Object.assign({}, loc, { assign(u) { goTo(String(u)); }, replace(u) { goTo(String(u), true); }, reload() { outward(); N.navigate(href, true); }, toString() { return href; } });
  Object.defineProperty(location, 'href', { get() { return href; }, set(u) { if (!settling) goTo(String(u)); }, enumerable: true, configurable: true });
  location.ancestorOrigins = Object.assign(farAbove ? farAbove.origins.slice() : [], { item(i) { return i in this ? this[i] : null; }, contains(o) { return this.includes(o); } });
  // ---------------------------------------------------------------- MutationObserver
  const observers = new Set();
  let delivering = false;
  const inside = (ancestor, id) => N.holds(ancestor, id);
  function deliverMutations() {
    delivering = false;
    for (const o of Array.from(observers)) {
      if (!o._queue.length) continue;
      const records = o._queue.splice(0);
      try { o._cb.call(o, records, o); } catch (e) { report(e); }
    }
  }
  function queueMutation(target, type, wants, fill) {
    for (const o of observers) {
      let hit = null;
      for (const reg of o._targets) {
        if (wants(reg.o) && (reg.id === target || (reg.o.subtree && N.holds(reg.id, target)))) { hit = reg; break; }
      }
      if (!hit) continue;
      const rec = { type, target: wrap(target), addedNodes: [], removedNodes: [], previousSibling: null, nextSibling: null, attributeName: null, attributeNamespace: null, oldValue: null };
      fill(rec, hit.o);
      o._queue.push(rec);
      if (!delivering) { delivering = true; Promise.resolve().then(deliverMutations); }
    }
  }
  class MutationObserver {
    constructor(cb) { if (typeof cb !== 'function') throw new TypeError('MutationObserver needs a callback'); def(this, '_cb', cb); def(this, '_targets', []); def(this, '_queue', []); }
    observe(target, opts) {
      if (!isNode(target)) throw new TypeError('not a Node');
      const o = Object.assign({}, opts);
      if (o.attributes === undefined && (o.attributeOldValue !== undefined || o.attributeFilter !== undefined)) o.attributes = true;
      if (o.characterData === undefined && o.characterDataOldValue !== undefined) o.characterData = true;
      if (!o.childList && !o.attributes && !o.characterData) throw new TypeError('nothing to observe');
      const i = this._targets.findIndex((r) => r.id === target[ID]);
      if (i >= 0) this._targets.splice(i, 1);
      this._targets.push({ id: target[ID], o });
      observers.add(this);
      watching = true;
    }
    disconnect() { this._targets.length = 0; this._queue.length = 0; observers.delete(this); }
    takeRecords() { return this._queue.splice(0); }
  }
  // ---------------------------------------------------------------- custom elements
  // Each document with a window has a registry of its own.
  const registries = new Map(), constructing = [];
  const NONE = new Map();
  const connected = (id) => { const top = N.top(id); return top === 0 || frameDocs.has(top); };
  function registryOf(id) {
    let doc = N.top(id);
    if (N.type(doc) !== 9) { const own = wrap(doc)._doc; doc = own ? own[ID] : 0; }
    return registries.get(doc) || NONE;
  }
  const call = (el, name, args) => { const f = el[name]; if (typeof f === 'function') { try { f.apply(el, args); } catch (e) { report(e); } } };
  function upgrade(el) {
    const d = registryOf(el[ID]).get(el.localName);
    if (!d || el._custom) return;
    def(el, '_custom', true);
    Object.setPrototypeOf(el, d.ctor.prototype);
    constructing.push({ el, ctor: d.ctor, used: false });
    try { new d.ctor(); } catch (e) { report(e); } finally { constructing.pop(); }
    for (const name of N.attrNames(el[ID])) if (d.observed.has(name)) call(el, 'attributeChangedCallback', [name, null, N.getAttr(el[ID], name), null]);
    if (connected(el[ID])) { call(el, 'connectedCallback', []); joined(el); }
  }
  // HTMLElement's constructor: during an upgrade it hands back the element being upgraded;
  // called directly (new MyElement()) it makes a fresh element of the registered name.
  function constructElement(target) {
    const now = constructing[constructing.length - 1];
    if (now && now.ctor === target && !now.used) { now.used = true; return now.el; }
    for (const [doc, registry] of registries) for (const [name, d] of registry) {
      if (d.ctor === target) {
        const el = wrap(N.create(1, name, null));
        if (doc !== 0) def(el, '_doc', wrap(doc));
        def(el, '_custom', true);
        Object.setPrototypeOf(el, target.prototype);
        return el;
      }
    }
    throw new TypeError('Illegal constructor');
  }
  function makeRegistry(doc) {
  const registry = new Map(), whenDefined = new Map();
  return {
    define(name, ctor) {
      name = String(name);
      if (!/^[a-z][a-z0-9._]*-[a-z0-9._-]*$/.test(name) || /^(annotation-xml|color-profile|font-face|font-face-src|font-face-uri|font-face-format|font-face-name|missing-glyph)$/.test(name)) fail('SyntaxError', 'not a valid custom element name: ' + name);
      if (typeof ctor !== 'function') throw new TypeError('not a constructor');
      if (registry.has(name) || Array.from(registry.values()).some((d) => d.ctor === ctor)) fail('NotSupportedError', name + ' is already defined');
      registry.set(name, { ctor, observed: new Set(Array.from(ctor.observedAttributes || [], String)) });
      if (ctor.formAssociated && !customControls.split(',').includes(name)) customControls += ',' + name;
      registries.set(doc, registry);
      watching = true;
      for (const id of N.shadowed() ? N.allUnder(doc).filter((k) => N.name(k) === name) : N.query(doc, name, false) || []) upgrade(wrap(id));
      const w = whenDefined.get(name);
      if (w) { whenDefined.delete(name); w.resolve(ctor); }
    },
    get(name) { const d = registry.get(String(name)); return d ? d.ctor : undefined; },
    getName(ctor) { for (const [name, d] of registry) if (d.ctor === ctor) return name; return null; },
    whenDefined(name) {
      name = String(name);
      if (registry.has(name)) return Promise.resolve(registry.get(name).ctor);
      let w = whenDefined.get(name);
      if (!w) { w = {}; w.promise = new Promise((r) => { w.resolve = r; }); whenDefined.set(name, w); }
      return w.promise;
    },
    upgrade(root) { if (isNode(root)) for (const id of [root[ID]].concat(N.query(root[ID], '*', false) || [])) if (N.type(id) === 1) upgrade(wrap(id)); },
  };
  }
  const customElements = makeRegistry(0);
  // ---- what a custom element keeps to itself: its place in a form, its validity, its states
  const ARIA = ('role ariaAtomic ariaAutoComplete ariaBusy ariaChecked ariaColCount ariaColIndex ariaColSpan ariaCurrent ariaDescription ariaDisabled ariaExpanded ariaHasPopup ariaHidden ariaInvalid ariaKeyShortcuts ariaLabel ariaLevel ariaLive ariaModal ' +
    'ariaMultiLine ariaMultiSelectable ariaOrientation ariaPlaceholder ariaPosInSet ariaPressed ariaReadOnly ariaRequired ariaRoleDescription ariaRowCount ariaRowIndex ariaRowSpan ariaSelected ariaSetSize ariaSort ariaValueMax ariaValueMin ariaValueNow ariaValueText').split(' ');
  const tellStates = (s) => { N.states(s._el[ID], JSON.stringify([...s._set])); ver++; };
  class CustomStateSet {
    constructor() { throw new TypeError('Illegal constructor'); }
    get size() { return this._set.size; }
    has(v) { return this._set.has(String(v)); }
    add(v) { v = String(v); if (!this._set.has(v)) { this._set.add(v); tellStates(this); } return this; }
    delete(v) { const had = this._set.delete(String(v)); if (had) tellStates(this); return had; }
    clear() { if (this._set.size) { this._set.clear(); tellStates(this); } }
    forEach(f, self) { for (const v of [...this._set]) f.call(self, v, v, this); }
    keys() { return this._set.values(); }
    values() { return this._set.values(); }
    entries() { return this._set.entries(); }
    [Symbol.iterator]() { return this._set.values(); }
  }
  const formy = (i) => { if (!i._el.constructor.formAssociated) fail('NotSupportedError', 'the element is not a control of forms'); };
  const plain = (v) => (typeof v === 'string' ? v : v && v.name !== undefined ? String(v.name) : String(v));
  // What the element sends with its form, by the name it has now.
  function formValue(i) {
    const name = i._el.getAttribute('name'), v = i._value;
    const list = v instanceof FormData ? v._list.map((e) => e.slice()) : v !== null && v !== undefined && name ? [[name, v]] : [];
    i._entries = list;
    N.formValue(i._el[ID], JSON.stringify(list.map((e) => [e[0], plain(e[1])])));
  }
  class ElementInternals {
    constructor() { throw new TypeError('Illegal constructor'); }
    get shadowRoot() { const s = N.shadow(this._el[ID]); return s === null ? null : wrap(s[0]); }
    get states() { return this._states; }
    get form() { formy(this); return formGetter.form.call(this._el); }
    get labels() { formy(this); const me = this._el; return staticList(nodes(N.query(0, 'label', false) || []).filter((l) => (l.htmlFor ? document.getElementById(l.htmlFor) : l.querySelector('input,button,select,textarea' + customControls)) === me)); }
    setFormValue(value, state) {
      formy(this);
      this._value = value instanceof FormData || value === null || value === undefined || (typeof File === 'function' && value instanceof File) ? value : String(value);
      this._state = state === undefined ? this._value : state;
      formValue(this);
    }
    setValidity(flags, message, anchor) {
      formy(this);
      let f = 0;
      if (flags !== undefined && flags !== null) { if (typeof flags !== 'object') throw new TypeError('the flags must be an object'); for (const k in FLAGS) if (flags[k]) f |= FLAGS[k]; }
      if (f && (message === undefined || message === '')) throw new TypeError('a message is needed for what is not valid');
      this._flags = f; this._message = f ? String(message) : ''; this._anchor = anchor || null;
    }
    get willValidate() { formy(this); const el = this._el; return !el.hasAttribute('disabled') && !el.hasAttribute('readonly') && !up(el, 'datalist') && !el.parentElement.closest('fieldset[disabled]'); }
    get validity() {
      formy(this);
      if (!this._validity) {
        const v = Object.create(ValidityState.prototype), me = this;
        for (const k in FLAGS) Object.defineProperty(v, k, { get() { return (me._flags & FLAGS[k]) !== 0; }, enumerable: true });
        Object.defineProperty(v, 'valid', { get() { return me._flags === 0; }, enumerable: true });
        this._validity = v;
      }
      return this._validity;
    }
    get validationMessage() { formy(this); return this._message; }
    checkValidity() { formy(this); if (!this.willValidate || !this._flags) return true; dispatch(this._el, new Event('invalid', { cancelable: true })); return false; }
    reportValidity() { formy(this); return sound([this._el], true); }
  }
  for (const k of ['_el', '_states', '_value', '_state', '_entries', '_flags', '_message', '_anchor', '_validity', '_form']) Object.defineProperty(ElementInternals.prototype, k, { value: null, writable: true, enumerable: false });
  for (const k of ARIA) Object.defineProperty(ElementInternals.prototype, k, { get() { const v = this._aria && this._aria[k]; return v === undefined ? null : v; }, set(v) { if (!this._aria) def(this, '_aria', {}); this._aria[k] = v === null ? null : String(v); }, configurable: true, enumerable: true });
  HTMLElement.prototype.attachInternals = function () {
    if (!this._custom || Array.from(this.constructor.disabledFeatures || []).includes('internals')) fail('NotSupportedError', 'only a custom element that allows it has internals');
    if (this._internals) fail('NotSupportedError', 'the internals are attached already');
    const i = Object.create(ElementInternals.prototype), s = Object.create(CustomStateSet.prototype);
    def(s, '_set', new Set()); def(s, '_el', this);
    for (const [k, v] of [['_el', this], ['_states', s], ['_entries', []], ['_flags', 0], ['_message', '']]) def(i, k, v);
    def(this, '_internals', i);
    internalsMade++;
    return i;
  };
  let internalsMade = 0;
  // Is a control of a form not fit to be sent?
  const unfit = (c) => (c._internals ? c.constructor.formAssociated && c._internals.willValidate && c._internals._flags !== 0 : c.willValidate && !c.validity.valid);
  // A custom control is told of the form it has come to belong to.
  function joined(el) {
    const i = el._internals;
    if (!i || !el.constructor.formAssociated) return;
    const form = connected(el[ID]) ? formGetter.form.call(el) : null;
    if (form === i._form) return;
    i._form = form;
    call(el, 'formAssociatedCallback', [form]);
  }
  const customIn = (id) => [id].concat(N.shadowed() ? N.allUnder(id) : N.children(id).length ? N.query(id, '*', false) || [] : []).filter((n) => N.type(n) === 1 && N.name(n).includes('-'));
  function attrMutated(id, name, old) {
    if (internalsMade) {
      const el = wrap(id), i = el._internals;
      if (i && el.constructor.formAssociated) {
        if (name === 'name' && i._value !== null && i._value !== undefined) formValue(i);
        else if (name === 'form') joined(el);
        else if (name === 'disabled' && (old === null) !== (N.getAttr(id, 'disabled') === null)) call(el, 'formDisabledCallback', [old === null]);
      }
    }
    queueMutation(id, 'attributes', (o) => o.attributes && (!o.attributeFilter || o.attributeFilter.includes(name)), (rec, o) => { rec.attributeNamespace = N.attrNs(id, name); rec.attributeName = rec.attributeNamespace === null ? name : name.slice(name.indexOf(':') + 1); if (o.attributeOldValue) rec.oldValue = old; });
    if (name === 'slot' && N.shadowed() && N.parent(id) !== null && N.shadow(N.parent(id)) !== null) { slotChanged(slotNamed(N.parent(id), old || '')); slotChanged(N.slotOf(id)); }
    if (registries.size && N.name(id).includes('-')) {
      const el = wrap(id), d = registryOf(id).get(N.name(id));
      if (d && el._custom && d.observed.has(name)) call(el, 'attributeChangedCallback', [name, old, N.getAttr(id, name), null]);
    }
  }
  function childMutated(parent, added, removed, prev, next) {
    queueMutation(parent, 'childList', (o) => o.childList, (rec) => { rec.addedNodes = added.map(wrap); rec.removedNodes = removed.map(wrap); rec.previousSibling = wrap(prev); rec.nextSibling = wrap(next); });
    if (N.shadowed()) slotsTouched(parent, added, removed);
    if (!registries.size) return;
    if (connected(parent)) {
      for (const a of added) for (const id of customIn(a)) { const el = wrap(id); if (el._custom) { call(el, 'connectedCallback', []); joined(el); } else upgrade(el); }
    }
    for (const r of removed) if (!connected(r)) for (const id of customIn(r)) { const el = wrap(id); if (el._custom) call(el, 'disconnectedCallback', []); }
  }
  function dataMutated(id, old) {
    queueMutation(id, 'characterData', (o) => o.characterData, (rec, o) => { if (o.characterDataOldValue) rec.oldValue = old; });
  }
  // ---------------------------------------------------------------- bytes, text and base64
  function btoa(s) {
    const out = N.base64(String(s));
    if (out === null) fail('InvalidCharacterError', 'btoa needs characters in the Latin-1 range');
    return out;
  }
  function atob(s) {
    const out = N.unbase64(String(s));
    if (out === null) fail('InvalidCharacterError', 'not valid base64');
    return out;
  }
  // Byte strings (one character per byte) are how bytes cross to and from the native side.
  const toByteString = (u8) => N.byteString(u8.buffer, u8.byteOffset, u8.length);
  const fromByteString = (s) => new Uint8Array(N.bytes(s));
  const utf8Encode = (str) => new Uint8Array(N.utf8(String(str)));
  function utf8Decode(u8, fatal) {
    const out = N.fromUtf8(u8.buffer, u8.byteOffset, u8.length, fatal);
    if (out === null) throw new TypeError('The encoded data was not valid');
    return out;
  }
  const bytesOf = (v) => {
    if ((ArrayBuffer.isView(v) ? v.buffer : v).detached) return new Uint8Array(0);
    if (v instanceof ArrayBuffer) return new Uint8Array(v);
    if (ArrayBuffer.isView(v)) return new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
    throw new TypeError('not an ArrayBuffer or a view of one');
  };
  class TextEncoder {
    get encoding() { return 'utf-8'; }
    encode(s) { return utf8Encode(s === undefined ? '' : s); }
    encodeInto(s, dest) { const b = utf8Encode(s), n = Math.min(b.length, dest.length); dest.set(b.subarray(0, n)); return { read: n === b.length ? String(s).length : utf8Decode(b.subarray(0, n)).length, written: n }; }
  }
  const ENCODINGS = { 'utf-8': 'utf-8', utf8: 'utf-8', 'unicode-1-1-utf-8': 'utf-8', 'utf-16le': 'utf-16le', 'utf-16': 'utf-16le', ucs2: 'utf-16le', 'utf-16be': 'utf-16be', latin1: 'windows-1252', 'iso-8859-1': 'windows-1252', ascii: 'windows-1252', 'us-ascii': 'windows-1252', 'windows-1252': 'windows-1252' };
  const CP1252 = '\u20AC\x81\u201A\u0192\u201E\u2026\u2020\u2021\u02C6\u2030\u0160\u2039\u0152\x8D\u017D\x8F\x90\u2018\u2019\u201C\u201D\u2022\u2013\u2014\u02DC\u2122\u0161\u203A\u0153\x9D\u017E\u0178';
  class TextDecoder {
    constructor(label, opts) {
      const enc = ENCODINGS[lower(label === undefined ? 'utf-8' : String(label)).trim()];
      if (!enc) throw new RangeError('unknown encoding: ' + label);
      def(this, '_enc', enc); def(this, '_fatal', !!(opts && opts.fatal)); def(this, '_bom', !!(opts && opts.ignoreBOM));
    }
    get encoding() { return this._enc; } get fatal() { return this._fatal; } get ignoreBOM() { return this._bom; }
    decode(input, opts) {
      let u8 = input === undefined ? new Uint8Array(0) : bytesOf(input);
      const more = !!(opts && opts.stream), begun = !!this._begun;
      if (this._rest) { const all = new Uint8Array(this._rest.length + u8.length); all.set(this._rest); all.set(u8, this._rest.length); u8 = all; }
      let keep = 0;
      if (more && this._enc === 'utf-8') {
        // A character that is not all there yet waits for the next piece.
        for (let back = 1; back <= 3 && back <= u8.length; back++) {
          const b = u8[u8.length - back];
          if (b >= 0xC0) { if ((b >= 0xF0 ? 4 : b >= 0xE0 ? 3 : 2) > back && b < 0xF5) keep = back; break; }
          if (b < 0x80) break;
        }
      } else if (more && this._enc !== 'windows-1252') keep = u8.length % 2;
      def(this, '_rest', keep ? u8.slice(u8.length - keep) : null);
      if (keep) u8 = u8.subarray(0, u8.length - keep);
      def(this, '_begun', more && (begun || u8.length > 0));
      let out;
      if (this._enc === 'utf-8') out = utf8Decode(u8, this._fatal);
      else if (this._enc === 'windows-1252') { out = ''; for (let i = 0; i < u8.length; i++) out += u8[i] >= 0x80 && u8[i] < 0xA0 ? CP1252[u8[i] - 0x80] : String.fromCharCode(u8[i]); }
      else { out = ''; const le = this._enc === 'utf-16le'; for (let i = 0; i + 1 < u8.length; i += 2) out += String.fromCharCode(le ? u8[i] | (u8[i + 1] << 8) : (u8[i] << 8) | u8[i + 1]); if (u8.length % 2) { if (this._fatal) throw new TypeError('The encoded data was not valid'); out += '\uFFFD'; } }
      return !this._bom && !begun && out.charCodeAt(0) === 0xFEFF ? out.slice(1) : out;
    }
  }
  // ---------------------------------------------------------------- structured clone and messaging
  function structuredClone(value, seen) {
    if (value === null || (typeof value !== 'object' && typeof value !== 'function')) { if (typeof value === 'symbol') fail('DataCloneError', 'a symbol cannot be cloned'); return value; }
    if (typeof value === 'function' || isNode(value)) fail('DataCloneError', 'the value cannot be cloned');
    seen = seen || new Map();
    if (seen.has(value)) return seen.get(value);
    let out;
    if (value instanceof Date) return new Date(value.getTime());
    if (value instanceof RegExp) return new RegExp(value.source, value.flags);
    if (value instanceof Blob) return value;
    if (value instanceof ArrayBuffer) return value.slice(0);
    if (ArrayBuffer.isView(value)) return value instanceof DataView ? new DataView(value.buffer.slice(0), value.byteOffset, value.byteLength) : new value.constructor(value);
    if (value instanceof Map) { out = new Map(); seen.set(value, out); for (const [k, v] of value) out.set(structuredClone(k, seen), structuredClone(v, seen)); return out; }
    if (value instanceof Set) { out = new Set(); seen.set(value, out); for (const v of value) out.add(structuredClone(v, seen)); return out; }
    if (value instanceof Error) { out = new value.constructor(value.message); seen.set(value, out); return out; }
    out = Array.isArray(value) ? [] : {};
    seen.set(value, out);
    for (const k of Object.keys(value)) out[k] = structuredClone(value[k], seen);
    return out;
  }
  class MessageEvent extends Event {
    constructor(type, init) { super(type, init); init = init || {}; this.data = init.data === undefined ? null : init.data; this.origin = init.origin || ''; this.lastEventId = init.lastEventId || ''; this.source = init.source || null; this.ports = init.ports || []; }
  }
  class MessagePort extends EventTarget {
    postMessage(data) { const other = this._other, copy = structuredClone(data); if (other && !other._closed) addTimer(() => { if (!other._closed) dispatch(other, new MessageEvent('message', { data: copy })); }, 0, [], false); }
    start() {} close() { def(this, '_closed', true); }
  }
  for (const k of ['message', 'messageerror']) Object.defineProperty(MessagePort.prototype, 'on' + k, { get() { return this['_on' + k] || null; }, set(f) { def(this, '_on' + k, typeof f === 'function' ? f : null); }, configurable: true });
  class MessageChannel { constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); def(this.port1, '_other', this.port2); def(this.port2, '_other', this.port1); } }
  class ErrorEvent extends Event {
    constructor(type, init) { super(type, init); init = init || {}; this.message = init.message || ''; this.filename = init.filename || ''; this.lineno = init.lineno || 0; this.colno = init.colno || 0; this.error = init.error === undefined ? null : init.error; }
  }
  class SecurityPolicyViolationEvent extends Event {
    constructor(type, init) {
      super(type, init); init = init || {};
      for (const k of ['documentURI', 'referrer', 'blockedURI', 'violatedDirective', 'effectiveDirective', 'originalPolicy', 'sourceFile', 'sample']) this[k] = init[k] === undefined ? '' : String(init[k]);
      this.disposition = init.disposition === 'report' ? 'report' : 'enforce';
      this.statusCode = init.statusCode || 0; this.lineNumber = init.lineNumber || 0; this.columnNumber = init.columnNumber || 0;
    }
  }
  class PopStateEvent extends Event { constructor(type, init) { super(type, init); this.state = init && init.state !== undefined ? init.state : null; } }
  class HashChangeEvent extends Event { constructor(type, init) { super(type, init); this.oldURL = (init && init.oldURL) || ''; this.newURL = (init && init.newURL) || ''; } }
  class ProgressEvent extends Event { constructor(type, init) { super(type, init); init = init || {}; this.lengthComputable = !!init.lengthComputable; this.loaded = init.loaded || 0; this.total = init.total || 0; } }
  class PointerEvent extends MouseEvent {
    constructor(type, init) { super(type, init); init = init || {}; this.pointerId = init.pointerId || 0; this.pointerType = init.pointerType || ''; this.isPrimary = !!init.isPrimary; this.width = init.width || 1; this.height = init.height || 1; this.pressure = init.pressure || 0; }
  }
  // ---------------------------------------------------------------- URL
  const URL_FIELDS = ['href', 'protocol', 'username', 'password', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin'];
  const formEncode = (s) => encodeURIComponent(s).replace(/%20/g, '+').replace(/[!'()~]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase());
  const formDecode = (s) => { s = s.replace(/\+/g, ' '); try { return decodeURIComponent(s); } catch (e) { return s; } };
  class URLSearchParams {
    constructor(init) {
      def(this, '_list', []); def(this, '_url', null);
      if (init === undefined || init === null) return;
      if (typeof init === 'object' && typeof init[Symbol.iterator] === 'function') { for (const pair of init) { const p = Array.from(pair); if (p.length !== 2) throw new TypeError('each pair needs a name and a value'); this._list.push([String(p[0]), String(p[1])]); } }
      else if (typeof init === 'object') { for (const k of Object.keys(init)) this._list.push([k, String(init[k])]); }
      else this._parse(String(init));
    }
    _parse(s) { this._list.length = 0; for (const part of s.replace(/^\?/, '').split('&')) { if (!part) continue; const i = part.indexOf('='); this._list.push(i < 0 ? [formDecode(part), ''] : [formDecode(part.slice(0, i)), formDecode(part.slice(i + 1))]); } }
    _changed() { if (this._url) { const q = this.toString(); this._url._apply('search', q ? '?' + q : '', true); } }
    get size() { return this._list.length; }
    append(k, v) { this._list.push([String(k), String(v)]); this._changed(); }
    delete(k, v) { k = String(k); const keep = this._list.filter((p) => p[0] !== k || (v !== undefined && p[1] !== String(v))); this._list.length = 0; this._list.push(...keep); this._changed(); }
    get(k) { const p = this._list.find((p) => p[0] === String(k)); return p ? p[1] : null; }
    getAll(k) { return this._list.filter((p) => p[0] === String(k)).map((p) => p[1]); }
    has(k, v) { return this._list.some((p) => p[0] === String(k) && (v === undefined || p[1] === String(v))); }
    set(k, v) { k = String(k); v = String(v); const i = this._list.findIndex((p) => p[0] === k); if (i < 0) this._list.push([k, v]); else { this._list[i][1] = v; for (let j = this._list.length - 1; j > i; j--) if (this._list[j][0] === k) this._list.splice(j, 1); } this._changed(); }
    sort() { const sorted = this._list.map((p, i) => [p, i]).sort((a, b) => (a[0][0] < b[0][0] ? -1 : a[0][0] > b[0][0] ? 1 : a[1] - b[1])).map((x) => x[0]); this._list.length = 0; this._list.push(...sorted); this._changed(); }
    forEach(f, self) { for (const p of this._list.slice()) f.call(self, p[1], p[0], this); }
    *entries() { for (const p of this._list) yield [p[0], p[1]]; }
    *keys() { for (const p of this._list) yield p[0]; }
    *values() { for (const p of this._list) yield p[1]; }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this._list.map((p) => formEncode(p[0]) + '=' + formEncode(p[1])).join('&'); }
  }
  // The bytes behind a blob: address are known to all threads.
  const blobAt = (u) => { if (!/^blob:/i.test(u)) return null; const f = N.blobGet(u); return f && new Blob([f[1]], { type: f[0] }); };
  class URL {
    constructor(url, base) {
      const parts = N.urlParse(String(url), base === undefined ? null : String(base));
      if (parts === null) throw new TypeError('Invalid URL: ' + url);
      def(this, '_p', parts); def(this, '_params', null);
    }
    static canParse(url, base) { return N.urlParse(String(url), base === undefined ? null : String(base)) !== null; }
    static parse(url, base) { try { return new URL(url, base); } catch (e) { return null; } }
    static createObjectURL(blob) { if (!(blob instanceof Blob)) throw new TypeError('not a Blob'); const u = 'blob:' + HOME + '/' + crypto.randomUUID(); N.blobPut(u, blob.type, blob._bytes.buffer, blob._bytes.byteOffset, blob._bytes.length); return u; }
    static revokeObjectURL(u) { N.blobDrop(String(u)); }
    // Rebuild the address with one part replaced and parse it again, so every part stays consistent.
    _apply(field, value, fromParams) {
      const p = this._p.slice(); p[URL_FIELDS.indexOf(field)] = value;
      const auth = p[2] ? p[2] + (p[3] ? ':' + p[3] : '') + '@' : '';
      const host = p[4] ? '//' + auth + p[4] + (p[5] ? ':' + p[5] : '') : (/^file:$/.test(p[1]) ? '//' : '');
      const next = N.urlParse(p[1] + host + p[6] + p[7] + p[8], null);
      if (next === null) return;
      this._p.length = 0; this._p.push(...next);
      if (!fromParams && this._params) this._params._parse(this._p[7]);
    }
    get searchParams() { if (!this._params) { const sp = new URLSearchParams(this._p[7]); def(sp, '_url', this); def(this, '_params', sp); } return this._params; }
    get origin() { return this._p[9]; }
    get host() { return this._p[4] + (this._p[5] ? ':' + this._p[5] : ''); }
    set host(v) { const m = /^([^:]*)(?::(\d*))?$/.exec(String(v)); if (m) { this._apply('hostname', m[1]); if (m[2] !== undefined) this._apply('port', m[2]); } }
    get href() { return this._p[0]; }
    set href(v) { const parts = N.urlParse(String(v), null); if (parts === null) throw new TypeError('Invalid URL: ' + v); this._p.length = 0; this._p.push(...parts); if (this._params) this._params._parse(this._p[7]); }
    toString() { return this._p[0]; }
    toJSON() { return this._p[0]; }
  }
  for (const f of ['protocol', 'username', 'password', 'hostname', 'port', 'pathname', 'search', 'hash']) {
    Object.defineProperty(URL.prototype, f, {
      get() { return this._p[URL_FIELDS.indexOf(f)]; },
      set(v) {
        v = String(v);
        if (f === 'protocol') v = v.replace(/:.*$/, '') + ':';
        if (f === 'search' && v && v[0] !== '?') v = '?' + v;
        if (f === 'hash' && v && v[0] !== '#') v = '#' + v;
        if (f === 'pathname' && this._p[4] && v[0] !== '/') v = '/' + v;
        this._apply(f, v);
      }, configurable: true, enumerable: true,
    });
  }
  // ---------------------------------------------------------------- Blob, File, FileReader, FormData
  class Blob {
    constructor(parts, opts) {
      const chunks = [];
      for (const p of parts === undefined ? [] : parts) chunks.push(p instanceof Blob ? p._bytes : p instanceof ArrayBuffer || ArrayBuffer.isView(p) ? bytesOf(p) : utf8Encode(String(p)));
      const all = new Uint8Array(chunks.reduce((n, c) => n + c.length, 0));
      let at = 0;
      for (const c of chunks) { all.set(c, at); at += c.length; }
      def(this, '_bytes', all);
      const type = opts && opts.type !== undefined ? String(opts.type) : '';
      def(this, '_type', /[^\x20-\x7E]/.test(type) ? '' : lower(type));
    }
    get size() { return this._src ? this._src[2] - this._src[1] : this._bytes.length; }
    get type() { return this._type; }
    slice(start, end, type) {
      const n = this.size, at = (v, d) => (v === undefined ? d : v < 0 ? Math.max(n + v, 0) : Math.min(v, n));
      const b = new Blob([], { type: type === undefined ? '' : type });
      const s = at(start, 0), e = Math.max(at(end, n), s);
      if (this._src) late(b, [this._src[0], this._src[1] + s, this._src[1] + e]); else def(b, '_bytes', this._bytes.slice(s, e));
      return b;
    }
    text() { return new Promise((yes) => yes(new TextDecoder().decode(this._bytes))); }
    arrayBuffer() { return new Promise((yes) => yes(this._bytes.slice().buffer)); }
    bytes() { return new Promise((yes) => yes(this._bytes.slice())); }
  }
  class File extends Blob {
    constructor(parts, name, opts) { if (arguments.length < 2) throw new TypeError('File needs its parts and a name'); super(parts, opts); def(this, '_name', String(name)); def(this, '_modified', opts && opts.lastModified !== undefined ? +opts.lastModified : Date.now()); }
    get name() { return this._name; }
    get lastModified() { return this._modified; }
    get webkitRelativePath() { return this._relative || ''; }
  }
  class FileReader extends EventTarget {
    constructor() { super(); this.readyState = 0; this.result = null; this.error = null; }
    _read(blob, make) {
      if (!(blob instanceof Blob)) throw new TypeError('not a Blob');
      if (this.readyState === 1) fail('InvalidStateError');
      this.readyState = 1; this.result = null; this.error = null;
      const size = blob.size;
      def(this, '_job', addTimer(() => {
        dispatch(this, new ProgressEvent('loadstart', { lengthComputable: true, total: size }));
        try { this.result = make(blob._bytes); } catch (e) { this.error = e; }
        this.readyState = 2;
        dispatch(this, new ProgressEvent(this.error ? 'error' : 'load', { lengthComputable: true, loaded: size, total: size }));
        dispatch(this, new ProgressEvent('loadend', { lengthComputable: true, loaded: size, total: size }));
      }, 0, [], false));
    }
    readAsText(blob, label) { this._read(blob, (b) => new TextDecoder(label === undefined ? 'utf-8' : label).decode(b)); }
    readAsArrayBuffer(blob) { this._read(blob, (b) => b.slice().buffer); }
    readAsDataURL(blob) { this._read(blob, (b) => 'data:' + (blob.type || 'application/octet-stream') + ';base64,' + btoa(toByteString(b))); }
    readAsBinaryString(blob) { this._read(blob, (b) => toByteString(b)); }
    abort() { if (this.readyState !== 1) return; clearTimer(this._job); this.readyState = 2; this.result = null; dispatch(this, new ProgressEvent('abort')); dispatch(this, new ProgressEvent('loadend')); }
  }
  Object.assign(FileReader, { EMPTY: 0, LOADING: 1, DONE: 2 });
  Object.assign(FileReader.prototype, { EMPTY: 0, LOADING: 1, DONE: 2 });
  const handlerProp = (cls, names) => { for (const k of names) Object.defineProperty(cls.prototype, 'on' + k, { get() { return (this._h && this._h[k]) || null; }, set(f) { if (!this._h) def(this, '_h', {}); this._h[k] = typeof f === 'function' ? f : null; }, configurable: true, enumerable: true }); };
  handlerProp(FileReader, ['loadstart', 'progress', 'load', 'abort', 'error', 'loadend']);
  // The forms that are being asked what they send.
  const gathering = new WeakSet();
  class FormData {
    constructor(form, by) {
      def(this, '_list', []);
      if (form === undefined || form === null) return;
      if (!isNode(form) || form.localName !== 'form') throw new TypeError('not a form');
      if (by !== undefined && by !== null) {
        if (!isNode(by) || !/^(submit|image)$/.test(by.type) || !/^(button|input)$/.test(by.localName)) throw new TypeError('The specified element is not a submit button.');
        if (by.form !== form) fail('NotFoundError', 'The specified element is not owned by this form element.');
      }
      if (gathering.has(form)) fail('InvalidStateError', 'The form is constructing its entry list already.');
      this._from(form, by || null);
    }
    // What a form would send, in tree order; `formdata` may change it. Answers whether it did.
    _from(form, by) {
      const list = this._list;
      for (const el of within(form, 'input,select,textarea,button' + customControls)) {
        if (el._internals) { if (!el.hasAttribute('disabled')) for (const e of el._internals._entries) list.push(e.slice()); continue; }
        const name = el.getAttribute('name'), type = el.type;
        if (el === by && type === 'image' && !el.disabled) { const dot = name ? name + '.' : ''; list.push([dot + 'x', '0'], [dot + 'y', '0']); continue; }
        if (!name || el.disabled || (el !== by && (/^(button|reset|submit|image)$/.test(type) || el.localName === 'button'))) continue;
        if (type === 'file') { for (const f of el.files.length ? el.files : [new File([], '', { type: 'application/octet-stream' })]) list.push([name, f]); continue; }
        if ((type === 'checkbox' || type === 'radio') && !el.checked) continue;
        if (el.localName === 'select') { for (const o of within(el, 'option')) if (o.selected && !o.disabled) list.push([name, o.value]); continue; }
        list.push([name, el.value]);
      }
      const was = list.slice(), e = new g.FormDataEvent('formdata', { bubbles: true, formData: this });
      gathering.add(form);
      e.isTrusted = true;
      try { dispatch(form, e); } finally { gathering.delete(form); }
      // Whoever keeps it may go on with it: what is sent is what it was now.
      def(this, '_list', list.slice());
      return was.length !== list.length || was.some((p, i) => p !== list[i]);
    }
    _entry(name, value, filename) {
      if (value instanceof Blob) { if (!(value instanceof File) || filename !== undefined) value = new File([value], filename !== undefined ? String(filename) : value instanceof File ? value.name : 'blob', { type: value.type }); return [String(name), value]; }
      return [String(name), String(value)];
    }
    append(name, value, filename) { this._list.push(this._entry(name, value, filename)); }
    set(name, value, filename) { const e = this._entry(name, value, filename), i = this._list.findIndex((p) => p[0] === e[0]); if (i < 0) this._list.push(e); else { this._list[i] = e; for (let j = this._list.length - 1; j > i; j--) if (this._list[j][0] === e[0]) this._list.splice(j, 1); } }
    delete(name) { name = String(name); for (let j = this._list.length - 1; j >= 0; j--) if (this._list[j][0] === name) this._list.splice(j, 1); }
    get(name) { const p = this._list.find((p) => p[0] === String(name)); return p ? p[1] : null; }
    getAll(name) { return this._list.filter((p) => p[0] === String(name)).map((p) => p[1]); }
    has(name) { return this._list.some((p) => p[0] === String(name)); }
    forEach(f, self) { for (const p of this._list.slice()) f.call(self, p[1], p[0], this); }
    *entries() { for (const p of this._list) yield [p[0], p[1]]; }
    *keys() { for (const p of this._list) yield p[0]; }
    *values() { for (const p of this._list) yield p[1]; }
    [Symbol.iterator]() { return this.entries(); }
  }
  // ---------------------------------------------------------------- fetch
  class Headers {
    constructor(init) {
      def(this, '_map', new Map());
      if (init === undefined || init === null) return;
      if (init instanceof Headers) { for (const [k, v] of init) this.append(k, v); }
      else if (typeof init[Symbol.iterator] === 'function') { for (const pair of init) { const p = Array.from(pair); if (p.length !== 2) throw new TypeError('each header needs a name and a value'); this.append(p[0], p[1]); } }
      else for (const k of Object.keys(init)) this.append(k, init[k]);
    }
    _name(n) { n = lower(String(n)); if (!/^[!#$%&'*+\-.^_`|~0-9a-z]+$/.test(n)) throw new TypeError('invalid header name: ' + n); return n; }
    append(n, v) { n = this._name(n); v = String(v).trim(); this._map.set(n, this._map.has(n) ? this._map.get(n) + ', ' + v : v); }
    set(n, v) { this._map.set(this._name(n), String(v).trim()); }
    get(n) { const v = this._map.get(this._name(n)); return v === undefined ? null : v; }
    has(n) { return this._map.has(this._name(n)); }
    delete(n) { this._map.delete(this._name(n)); }
    // Those of what came from the network, or was asked for by others, stay as they are.
    _lock() { const no = () => { throw new TypeError('these headers cannot be changed'); }; for (const k of ['append', 'set', 'delete']) def(this, k, no); return this; }
    forEach(f, self) { for (const [k, v] of this) f.call(self, v, k, this); }
    *entries() { for (const k of Array.from(this._map.keys()).sort()) yield [k, this._map.get(k)]; }
    *keys() { for (const [k] of this.entries()) yield k; }
    *values() { for (const [, v] of this.entries()) yield v; }
    [Symbol.iterator]() { return this.entries(); }
  }
  // A request or response body as bytes, with the content type it implies.
  function encodeBody(body) {
    if (body === undefined || body === null) return [null, null];
    if (typeof body === 'string') return [utf8Encode(body), 'text/plain;charset=UTF-8'];
    if (body instanceof URLSearchParams) return [utf8Encode(body.toString()), 'application/x-www-form-urlencoded;charset=UTF-8'];
    if (body instanceof Blob) return [body._bytes, body.type || null];
    if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) return [bytesOf(body).slice(), null];
    if (body instanceof FormData) {
      const boundary = '----formdata-' + crypto.randomUUID().replace(/-/g, '');
      const esc = (s) => s.replace(/\r?\n/g, '%0D%0A').replace(/"/g, '%22');
      const parts = [];
      for (const [name, value] of body) {
        parts.push('--' + boundary + '\r\nContent-Disposition: form-data; name="' + esc(name) + '"');
        if (value instanceof Blob) parts.push('; filename="' + esc(value.name) + '"\r\nContent-Type: ' + (value.type || 'application/octet-stream') + '\r\n\r\n', value, '\r\n');
        else parts.push('\r\n\r\n' + value.replace(/\r?\n/g, '\r\n') + '\r\n');
      }
      parts.push('--' + boundary + '--\r\n');
      return [new Blob(parts)._bytes, 'multipart/form-data; boundary=' + boundary];
    }
    return [utf8Encode(String(body)), 'text/plain;charset=UTF-8'];
  }
  // Filled in by streams.js.
  const streams = g.__streams = { pack: N.pack };
  const used = (r) => !!r._used || !!(r._stream && streams.touched(r._stream));
  const Body = {
    _take() {
      if (used(this) || (this._stream && this._stream.locked)) return Promise.reject(new TypeError('the body has already been read'));
      if (this._from) return streams.collect(this._stream);
      if (this._body) { def(this, '_used', true); if (this._stream) this._stream.cancel(); }
      return Promise.resolve(this._body || new Uint8Array(0));
    },
    arrayBuffer() { return this._take().then((b) => b.slice().buffer); },
    bytes() { return this._take().then((b) => b.slice()); },
    blob() { return this._take().then((b) => new Blob([b], { type: this.headers.get('content-type') || '' })); },
    text() { return this._take().then((b) => new TextDecoder().decode(b)); },
    json() { return this.text().then(JSON.parse); },
    formData() { return this.text().then((t) => { const f = new FormData(); for (const [k, v] of new URLSearchParams(t)) f.append(k, v); return f; }); },
  };
  class Request {
    constructor(input, init) {
      init = init || {};
      const from = input instanceof Request ? input : null;
      const parts = N.urlParse(from ? from.url : String(input), homeBase());
      if (parts === null) throw new TypeError('Invalid URL: ' + input);
      if (!from && /^[a-z]+:\/\/[^/?#]*@/i.test(parts[0])) throw new TypeError('an address with a name or password in it cannot be asked for');
      def(this, '_url', parts[0]);
      const method = String(init.method || (from ? from.method : 'GET')).toUpperCase();
      if (!/^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/.test(method) || /^(CONNECT|TRACE|TRACK)$/.test(method)) throw new TypeError('method not allowed: ' + method);
      def(this, '_method', method);
      def(this, '_headers', new Headers(init.headers || (from ? from.headers : undefined)));
      let body = init.body !== undefined ? init.body : from ? from._body : null;
      if (body !== null && body !== undefined && (method === 'GET' || method === 'HEAD')) throw new TypeError('a GET or HEAD request cannot have a body');
      const enc = body instanceof Uint8Array && from ? [body, null] : encodeBody(body);
      def(this, '_body', enc[0]);
      if (enc[1] && !this._headers.has('content-type')) this._headers.set('content-type', enc[1]);
      if (init.mode !== undefined && String(init.mode) === 'navigate') throw new TypeError('Invalid mode');
      if (init.redirect !== undefined && !/^(follow|error|manual)$/.test(init.redirect)) throw new TypeError('Invalid redirect');
      if (init.cache !== undefined && !/^(default|no-store|reload|no-cache|force-cache|only-if-cached)$/.test(init.cache)) throw new TypeError('Invalid cache');
      for (const k of ['mode', 'credentials', 'cache', 'redirect', 'referrer', 'integrity']) def(this, '_' + k, init[k] !== undefined ? String(init[k]) : from ? from[k] : { mode: 'cors', credentials: 'same-origin', cache: 'default', redirect: 'follow', referrer: 'about:client', integrity: '' }[k]);
      if (!/^(cors|no-cors|same-origin|navigate)$/.test(this._mode)) throw new TypeError('Invalid mode');
      // What was asked for as a page is that no more once something is said about it.
      if (this._mode === 'navigate' && Object.keys(init).length) def(this, '_mode', 'same-origin');
      if (!/^(omit|same-origin|include)$/.test(this._credentials)) throw new TypeError('Invalid credentials');
      def(this, '_signal', init.signal || (from ? from.signal : null) || new AbortController().signal);
    }
    get url() { return this._url; } get method() { return this._method; } get headers() { return this._headers; } get signal() { return this._signal; }
    get mode() { return this._mode; } get credentials() { return this._credentials; } get cache() { return this._cache; } get redirect() { return this._redirect; }
    get referrer() { return this._referrer; } get integrity() { return this._integrity; } get bodyUsed() { return used(this); }
    get destination() { return this._destination || ''; } get isReloadNavigation() { return !!this._reload; } get isHistoryNavigation() { return false; } get keepalive() { return false; } get referrerPolicy() { return ''; }
    clone() { if (used(this)) throw new TypeError('the body has already been read'); const r = new Request(this); for (const k of ['_destination', '_reload', '_mode']) def(r, k, this[k]); return r; }
  }
  class Response {
    constructor(body, init) {
      init = init || {};
      const status = init.status === undefined ? 200 : init.status | 0;
      if (status < 200 || status > 599) throw new RangeError('status must be from 200 to 599');
      if (body && [101, 204, 205, 304].includes(status)) throw new TypeError('a response of status ' + status + ' has no body');
      const flows = g.ReadableStream !== undefined && body instanceof g.ReadableStream;
      if (flows && (body.locked || streams.touched(body))) throw new TypeError('the stream is in use');
      const enc = flows ? [null, null] : encodeBody(body);
      if (flows) { def(this, '_stream', body); def(this, '_from', true); }
      def(this, '_body', enc[0]); def(this, '_status', status); def(this, '_statusText', init.statusText === undefined ? '' : String(init.statusText));
      def(this, '_headers', new Headers(init.headers)); def(this, '_url', ''); def(this, '_type', 'default'); def(this, '_redirected', false);
      if (enc[1] && !this._headers.has('content-type')) this._headers.set('content-type', enc[1]);
    }
    static error() { const r = new Response(null); def(r, '_status', 0); def(r, '_type', 'error'); r._headers._lock(); return r; }
    static redirect(url, status) { status = status === undefined ? 302 : status; if (![301, 302, 303, 307, 308].includes(status)) throw new RangeError('not a redirect status'); const r = new Response(null, { status: 200, headers: { location: new URL(url, N.env('url')).href } }); def(r, '_status', status); r._headers._lock(); return r; }
    static json(data, init) { const r = new Response(JSON.stringify(data), init); if (!(init && init.headers && new Headers(init.headers).has('content-type'))) r.headers.set('content-type', 'application/json'); return r; }
    get status() { return this._status; } get ok() { return this._status >= 200 && this._status < 300; } get statusText() { return this._statusText; }
    get headers() { return this._headers; } get url() { return this._url; } get type() { return this._type; } get redirected() { return this._redirected; }
    get bodyUsed() { return used(this); }
    get body() {
      if (this._stream === undefined) {
        const b = this._body;
        def(this, '_stream', b === null || b === undefined ? null : streams.ofBytes(b));
        // Its bytes can be read only once, either way.
        if (this._used && this._stream) this._stream.cancel();
      }
      return this._stream;
    }
    clone() { if (used(this) || (this._stream && this._stream.locked)) throw new TypeError('the body has already been read'); let mine = this._body; if (this._from) { const [a, b] = this._stream.tee(); def(this, '_stream', a); mine = b; } const r = new Response(mine, { status: 200, headers: this._headers }); for (const k of ['_status', '_statusText', '_url', '_type', '_redirected', '_hidden']) def(r, k, this[k]); return r; }
  }
  for (const cls of [Request, Response]) for (const k in Body) def(cls.prototype, k, Body[k]);
  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    static abort(reason) { const s = new AbortSignal(); s.aborted = true; s.reason = reason === undefined ? new DOMException('The operation was aborted', 'AbortError') : reason; return s; }
    static timeout(ms) { const s = new AbortSignal(); addTimer(() => { if (s.aborted) return; s.aborted = true; s.reason = new DOMException('The operation timed out', 'TimeoutError'); dispatch(s, new Event('abort')); }, ms, [], false); return s; }
  }
  handlerProp(AbortSignal, ['abort']);
  class AbortController {
    constructor() { def(this, '_signal', new AbortSignal()); }
    get signal() { return this._signal; }
    abort(reason) { const s = this._signal; if (s.aborted) return; s.aborted = true; s.reason = reason === undefined ? new DOMException('The operation was aborted', 'AbortError') : reason; dispatch(s, new Event('abort')); }
  }
  const STATUS_TEXT = { 200: 'OK', 201: 'Created', 202: 'Accepted', 204: 'No Content', 206: 'Partial Content', 301: 'Moved Permanently', 302: 'Found', 304: 'Not Modified', 400: 'Bad Request', 401: 'Unauthorized', 403: 'Forbidden', 404: 'Not Found', 405: 'Method Not Allowed', 410: 'Gone', 429: 'Too Many Requests', 500: 'Internal Server Error', 502: 'Bad Gateway', 503: 'Service Unavailable' };
  // Carry out a request. Answers null on a network error, else { status, type, bytes, url, headers }.
  // `how` says what it is for and what else there is to say of it, in words (see js.rs).
  const askingFor = (from = cspFrom) => (from && from.ownerDocument && frameDocs.has(from.ownerDocument[ID]) ? from.ownerDocument[ID] : 0);
  function transfer(url, method, headers, body, mode, credentials, how) {
    const blob = blobAt(url);
    if (blob) return method === 'GET' ? { status: 200, type: blob.type, bytes: blob._bytes, url, headers: [['content-type', blob.type], ['content-length', String(blob.size)]] } : null;
    // A request that is waited for is held to the policy like one that is not.
    if (cspOn && mode !== 'script' && !cspAsk('connect', url, null, false, cspFrom)) return null;
    return answer(N.fetch(url, method, body ? toByteString(body) : null, JSON.stringify(headers), true, mode, credentials, how || '', askingFor()));
  }
  function answer(r) {
    if (r === null) return null;
    let list = [];
    try { list = JSON.parse(r[4]); } catch (e) { /* no headers */ }
    const out = { status: r[0], type: r[1], bytes: fromByteString(r[2]), url: r[3], headers: list };
    // What is known of the answer beside its headers comes along under names that no header can have.
    if (list.some((h) => h[0][0] === ':')) {
      const get = (n) => { const h = list.find((h) => h[0] === n); return h ? h[1] : undefined; };
      out.kind = get(':type'); out.hidden = +get(':hidden') || 0; out.statusText = get(':status-text'); out.redirected = get(':redirected') !== undefined;
      out.serviced = !out.hidden; out.from = get(':from');
      out.headers = list = list.filter((h) => h[0][0] !== ':');
    }
    if (!list.some((h) => h[0] === 'content-type') && r[1]) list.push(['content-type', r[1]]);
    return out;
  }
  // The same without waiting for it: `then` gets the answer. Answers a function that calls it off.
  function transferLater(url, method, headers, body, mode, credentials, then, how) {
    if (/^blob:/i.test(url)) { const t = addTimer(() => then(transfer(url, method, headers, body, mode, credentials, how)), 0, [], false); return () => clearTimer(t); }
    if (cspOn && mode !== 'script' && !cspAsk('connect', url, null, false, cspFrom)) { addTimer(() => then(null), 0, [], false); return () => {}; }
    const id = N.send(url, method, body ? toByteString(body) : null, JSON.stringify(headers), mode, credentials, how || '', askingFor());
    if (!id) { addTimer(() => then(null), 0, [], false); return () => {}; }
    const told = (r) => then(answer(r));
    told.doc = askingFor(); told.what = mode === 'script' ? 2 : then.own ? 1 : 0;
    requests.set(id, told);
    return () => requests.delete(id);
  }
  function decodeText(r) {
    const cs = /charset=([^;]+)/i.exec(r.type || '');
    try { return new TextDecoder(cs ? cs[1].trim().replace(/"/g, '') : 'utf-8').decode(r.bytes); } catch (e) { return new TextDecoder().decode(r.bytes); }
  }
  function fetch(input, init) {
    return new Promise((resolve, reject) => {
      const req = new Request(input, init), signal = req.signal;
      if (signal.aborted) { reject(signal.reason); return; }
      let stop = null;
      signal.addEventListener('abort', () => { if (stop) stop(); reject(signal.reason); });
      stop = transferLater(req.url, req.method, Array.from(req.headers), req._body, req.mode, req.credentials, (r) => {
        if (r === null || !intact(r, req.integrity)) { reject(new TypeError('Failed to fetch')); return; }
        resolve(fetched(r, req.url));
      }, (req.redirect === 'follow' ? '' : req.redirect) + (/^(no-store|reload|no-cache)$/.test(req.cache) ? ' again' : '') + (init && init.keepalive ? ' lasts' : ''));
    });
  }
  // The Response that an answer from the network, or from a service worker, is.
  function fetched(r, asked) {
    const res = new Response(null), bare = (u) => u.replace(/#.*$/, '');
    if (r.hidden || r.status === 0) {
      // Whose it is, and what it says, is not for scripts to know.
      const kind = r.kind || 'opaque';
      def(res, '_status', 0); def(res, '_type', kind); def(res, '_hidden', r.hidden); def(res, '_url', kind === 'opaqueredirect' ? bare(asked) : '');
      res._headers._lock();
      return res;
    }
    const empty = !r.bytes.length && [204, 205, 304].includes(r.status);
    def(res, '_body', empty ? null : r.bytes); def(res, '_status', r.status); def(res, '_statusText', r.serviced ? r.statusText || '' : STATUS_TEXT[r.status] || ''); def(res, '_headers', new Headers(r.headers)._lock());
    const url = bare(r.serviced && r.from || r.url);
    def(res, '_url', url); def(res, '_type', r.kind || ((!opaque && N.urlParse(r.url)[9] === HOME) || /^(data|blob):/.test(r.url) ? 'basic' : 'cors')); def(res, '_redirected', r.redirected || (!r.from && url !== bare(asked)));
    return res;
  }
  // ---------------------------------------------------------------- storage
  class Storage {}
  function makeStorage(load, save) {
    let data = null;
    const all = () => { if (data === null) { data = new Map(); try { const o = JSON.parse(load()); for (const k of Object.keys(o)) data.set(k, String(o[k])); } catch (e) { /* start empty */ } } return data; };
    const write = () => { const o = {}; for (const [k, v] of all()) o[k] = v; save(JSON.stringify(o)); };
    const api = {
      getItem(k) { const v = all().get(String(k)); return v === undefined ? null : v; },
      setItem(k, v) { all().set(String(k), String(v)); write(); },
      removeItem(k) { if (all().delete(String(k))) write(); },
      clear() { if (all().size) { all().clear(); write(); } },
      key(i) { const k = Array.from(all().keys())[i >>> 0]; return k === undefined ? null : k; },
    };
    return new Proxy(Object.create(Storage.prototype), {
      get(t, k) { if (k === 'length') return all().size; if (typeof k !== 'string') return Reflect.get(t, k); if (k in api) return api[k]; const v = all().get(k); return v === undefined ? Reflect.get(t, k) : v; },
      set(t, k, v) { if (typeof k === 'string') api.setItem(k, v); return true; },
      has(t, k) { return typeof k === 'string' && (k === 'length' || k in api || all().has(k)); },
      deleteProperty(t, k) { if (typeof k === 'string') api.removeItem(k); return true; },
      ownKeys() { return Array.from(all().keys()); },
      getOwnPropertyDescriptor(t, k) { const v = typeof k === 'string' ? all().get(k) : undefined; return v === undefined ? undefined : { value: v, writable: true, enumerable: true, configurable: true }; },
    });
  }
  // localStorage is kept on disk per origin; sessionStorage lasts as long as the page.
  const localStorage = makeStorage(() => N.storeGet(), (json) => N.storeSet(json));
  const sessionStorage = makeStorage(() => '{}', () => {});
  // ---------------------------------------------------------------- crypto
  const INT_ARRAYS = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array];
  const crypto = {
    getRandomValues(a) {
      if (!INT_ARRAYS.some((t) => a instanceof t) && !(typeof BigInt64Array !== 'undefined' && (a instanceof BigInt64Array || a instanceof BigUint64Array))) fail('TypeMismatchError', 'getRandomValues needs an integer typed array');
      if (a.byteLength > 65536) fail('QuotaExceededError', 'getRandomValues fills at most 65536 bytes');
      new Uint8Array(a.buffer, a.byteOffset, a.byteLength).set(fromByteString(N.random(a.byteLength)));
      return a;
    },
    randomUUID() {
      const b = fromByteString(N.random(16));
      b[6] = (b[6] & 0x0F) | 0x40; b[8] = (b[8] & 0x3F) | 0x80;
      const h = Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
      return h.slice(0, 8) + '-' + h.slice(8, 12) + '-' + h.slice(12, 16) + '-' + h.slice(16, 20) + '-' + h.slice(20);
    },
    subtle: {
      digest(alg, data) {
        return new Promise((resolve, reject) => {
          const name = typeof alg === 'string' ? alg : alg && alg.name;
          const out = N.digest(String(name), toByteString(bytesOf(data)));
          if (out === null) reject(new DOMException('Unrecognized algorithm: ' + name, 'NotSupportedError')); else resolve(fromByteString(out).buffer);
        });
      },
    },
  };
  // ---------------------------------------------------------------- DOMParser, matchMedia
  class DOMParser {
    parseFromString(text, type) {
      type = String(type);
      if (!/^(text\/html|text\/xml|application\/xml|application\/xhtml\+xml|image\/svg\+xml)$/.test(type)) throw new TypeError('unsupported type: ' + type);
      if (type === 'text/html') {
        const doc = document.implementation.createHTMLDocument('');
        N.parseDoc(doc[ID], String(text)); ver++;
        def(doc, '_url', document.URL);
        // The scripts of a document read from text do not run, there or wherever they are moved to.
        if (/<script/i.test(text)) for (const id of N.query(doc[ID], 'script', false) || []) def(wrap(id), '_ran', true);
        return doc;
      }
      const doc = wrap(N.parseXml(String(text), type));
      def(doc, '_url', document.URL);
      for (const id of N.byTag(doc[ID], '*')) if (N.name(id) === 'script') def(wrap(id), '_ran', true);
      return doc;
    }
  }
  class XMLSerializer {
    serializeToString(node) {
      if (node instanceof Attr) return '';
      if (!isNode(node)) throw new TypeError('not a Node');
      return N.writeXml(node[ID], true, false);
    }
  }
  class MediaQueryList extends EventTarget {
    constructor(q) { super(); def(this, '_q', q); }
    get media() { return this._q; }
    get matches() { return N.media(this._q); }
    addListener(f) { this.addEventListener('change', f); }
    removeListener(f) { this.removeEventListener('change', f); }
  }
  handlerProp(MediaQueryList, ['change']);
  const mediaLists = [];
  function matchMedia(q) { const l = new MediaQueryList(String(q)); def(l, '_was', l.matches); mediaLists.push(l); return l; }
  class XMLHttpRequestEventTarget extends EventTarget {}
  class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
  class XMLHttpRequest extends XMLHttpRequestEventTarget {
    constructor() {
      super(); this.readyState = 0; this.status = 0; this.statusText = ''; this.responseType = ''; this.withCredentials = false; this.timeout = 0; this.responseURL = '';
      def(this, '_upload', new XMLHttpRequestUpload()); def(this, '_req', []); def(this, '_stop', null); def(this, '_timer', 0); def(this, '_res', null); def(this, '_mime', null);
    }
    get upload() { return this._upload; }
    open(method, url, async) {
      const parts = N.urlParse(String(url), homeBase());
      if (parts === null) fail('SyntaxError', 'Invalid URL');
      def(this, '_method', String(method).toUpperCase()); def(this, '_url', parts[0]); def(this, '_async', async !== false);
      this._req.length = 0; def(this, '_res', null); def(this, '_sent', false); this.status = 0; this.statusText = '';
      this._state(1);
    }
    setRequestHeader(n, v) { if (this.readyState !== 1 || this._sent) fail('InvalidStateError'); this._req.push([String(n), String(v)]); }
    overrideMimeType(m) { if (this.readyState >= 3) fail('InvalidStateError'); def(this, '_mime', String(m)); }
    abort() { sending.delete(this); if (this._job !== undefined) clearTimer(this._job); if (this._timer) { clearTimer(this._timer); this._timer = 0; } if (this._stop) this._stop(); const busy = this._sent && this.readyState !== 4; def(this, '_sent', false); def(this, '_res', null); this.status = 0; if (busy) { this._state(4); this._fire('abort'); this._fire('loadend'); } this.readyState = 0; }
    // The page's load was stopped with this under way.
    _broken() { if (!sending.delete(this)) return; clearTimer(this._job); if (this._timer) { clearTimer(this._timer); this._timer = 0; } def(this, '_sent', false); def(this, '_res', null); this.status = 0; this._state(4); this._fire('abort'); this._fire('loadend'); }
    getResponseHeader(n) { if (!this._res) return null; const k = lower(n), v = this._res.headers.filter((h) => h[0] === k).map((h) => h[1]); return v.length ? v.join(', ') : null; }
    getAllResponseHeaders() { return this._res ? this._res.headers.map((h) => h[0] + ': ' + h[1] + '\r\n').join('') : ''; }
    _state(s) { this.readyState = s; dispatch(this, new Event('readystatechange')); }
    _fire(type, target) { const n = this._res ? this._res.bytes.length : 0; dispatch(target || this, new ProgressEvent(type, { lengthComputable: !!this._res, loaded: n, total: n })); }
    // The type of what came: as the script said or, without that, as the server did.
    _type() { const fits = (t) => /^\s*[\w!#$%&'*+.^`|~-]+\/[\w!#$%&'*+.^`|~-]+\s*(?:;|$)/.test(t), t = this._res && this._res.type; return this._mime !== null ? (fits(this._mime) ? this._mime : 'application/octet-stream') : t && fits(t) ? t : 'text/xml'; }
    get responseText() {
      if (this.responseType !== '' && this.responseType !== 'text') fail('InvalidStateError');
      if (!this._res || this.readyState < 3) return '';
      if (this._text === undefined) def(this, '_text', this._decoded());
      return this._text;
    }
    _decoded() { const cs = /charset=([^;]+)/i.exec(this._type()) || /charset=([^;]+)/i.exec((this._res && this._res.type) || ''); let dec; try { dec = new TextDecoder(cs ? cs[1].trim().replace(/"/g, '') : 'utf-8'); } catch (e) { dec = new TextDecoder(); } return dec.decode(this._res.bytes); }
    get responseXML() {
      if (this.responseType !== '' && this.responseType !== 'document') fail('InvalidStateError');
      if (!this._res || this.readyState !== 4) return null;
      if (this._doc === undefined) {
        const mime = this._type(), type = lower(mime.split(';')[0].trim());
        let doc = null;
        if (/^(?:text\/xml|application\/xml|[^\/]+\/.+\+xml)$/.test(type)) {
          const id = N.xmlOf(toByteString(this._res.bytes), mime);
          doc = id === null ? null : wrap(id);
          if (doc) for (const s of N.byTag(id, '*')) if (N.name(s) === 'script') def(wrap(s), '_ran', true);
        } else if (type === 'text/html' && this.responseType === 'document') doc = new DOMParser().parseFromString(this._decoded(), 'text/html');
        if (doc) { def(doc, '_url', this.responseURL); const at = Date.parse(this.getResponseHeader('last-modified')); if (at === at) def(doc, '_changed', at); }
        def(this, '_doc', doc);
      }
      return this._doc;
    }
    get response() {
      const t = this.responseType;
      if (t === '' || t === 'text') return this.responseText;
      if (!this._res || this.readyState !== 4) return null;
      if (this._out === undefined) {
        let out = null;
        if (t === 'json') { try { out = JSON.parse(new TextDecoder().decode(this._res.bytes)); } catch (e) { out = null; } }
        else if (t === 'arraybuffer') out = this._res.bytes.slice().buffer;
        else if (t === 'blob') out = new Blob([this._res.bytes], { type: this._type() });
        else if (t === 'document') out = this.responseXML;
        def(this, '_out', out);
      }
      return this._out;
    }
    send(body) {
      if (this.readyState !== 1 || this._sent) fail('InvalidStateError');
      def(this, '_sent', true);
      delete this._text; delete this._doc; delete this._out;
      const none = this._method === 'GET' || this._method === 'HEAD';
      let enc = [null, null];
      if (!none && isNode(body)) enc = inXml(body) ? [utf8Encode(new XMLSerializer().serializeToString(body)), 'application/xml;charset=UTF-8'] : [utf8Encode(N.serialize(body[ID], typeOf(body) !== 9)), 'text/html;charset=UTF-8'];
      else if (!none) enc = encodeBody(body);
      const headers = this._req.slice();
      if (enc[1] && !headers.some((h) => lower(h[0]) === 'content-type')) headers.push(['Content-Type', enc[1]]);
      // The document that sent it is the one whose policy it is held to, when it goes later too.
      const from = cspFrom, go = () => { const was = cspFrom; cspFrom = from; try { run0(); } finally { cspFrom = was; } };
      const run0 = () => {
        this._fire('loadstart');
        if (enc[0]) { for (const t of ['loadstart', 'progress', 'load', 'loadend']) dispatch(this._upload, new ProgressEvent(t, { lengthComputable: true, loaded: enc[0].length, total: enc[0].length })); }
        if (this._async) this._stop = transferLater(this._url, this._method, headers, enc[0], 'cors', this.withCredentials ? 'include' : 'same-origin', done); else done(transfer(this._url, this._method, headers, enc[0], 'cors', this.withCredentials ? 'include' : 'same-origin'));
      };
      const done = (r) => {
        sending.delete(this);
        if (this._timer) { clearTimer(this._timer); this._timer = 0; }
        if (r === null) { this._state(4); def(this, '_sent', false); this._fire('error'); this._fire('loadend'); if (!this._async) fail('NetworkError'); return; }
        def(this, '_res', r);
        this.status = r.status; this.statusText = r.serviced ? r.statusText || '' : STATUS_TEXT[r.status] || ''; this.responseURL = (r.from || r.url).replace(/#.*$/, '');
        this._state(2); this._state(3); this._fire('progress'); this._state(4);
        def(this, '_sent', false);
        this._fire('load'); this._fire('loadend');
      };
      done.own = true;
      if (this._async) {
        sending.set(this, askingFor());
        def(this, '_job', addTimer(go, 0, [], false));
        if (+this.timeout > 0) this._timer = addTimer(() => {
          this._timer = 0;
          if (!this._sent) return;
          sending.delete(this);
          if (this._stop) this._stop();
          this._state(4); def(this, '_sent', false); this._fire('timeout'); this._fire('loadend');
        }, +this.timeout, [], false);
      } else go();
    }
  }
  handlerProp(XMLHttpRequestEventTarget, ['loadstart', 'progress', 'abort', 'error', 'load', 'timeout', 'loadend']);
  handlerProp(XMLHttpRequest, ['readystatechange']);
  Object.assign(XMLHttpRequest, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
  Object.assign(XMLHttpRequest.prototype, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
  // ---------------------------------------------------------------- WebSocket
  class CloseEvent extends Event { constructor(t, i) { super(t, i); i = i || {}; this.wasClean = !!i.wasClean; this.code = i.code | 0; this.reason = i.reason === undefined ? '' : String(i.reason); } }
  class WebSocket extends EventTarget {
    constructor(url, protocols) {
      super();
      const u = N.urlParse(String(url), homeBase());
      if (u === null) fail('SyntaxError', 'Invalid URL');
      const at = u[0].replace(/^http/, 'ws');
      if (!/^wss?:/.test(at) || at.includes('#')) fail('SyntaxError', 'Not the address of a WebSocket: ' + url);
      const list = protocols === undefined ? [] : typeof protocols === 'string' ? [protocols] : Array.from(protocols, String);
      if (new Set(list).size !== list.length || list.some((p) => !/^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/.test(p))) fail('SyntaxError', 'Invalid protocol');
      if (location.protocol === 'https:' && at.startsWith('ws:') && !/^(localhost|127\.0\.0\.1)$/.test(u[4])) fail('SecurityError', 'A secure page needs a secure WebSocket');
      this.binaryType = 'blob';
      def(this, '_url', at); def(this, '_state', 0); def(this, '_protocol', ''); def(this, '_ext', '');
      // Where the policy does not let the page connect, the socket fails as one that reached nobody.
      if (cspOn && !cspAsk('connect', at)) { def(this, '_n', 0); addTimer(() => this._heard([0, 'close', 1006, '', false]), 0, [], false); return; }
      def(this, '_n', N.socket(at, list.join(', ')));
      sockets.set(this._n, this);
    }
    get url() { return this._url; } get readyState() { return this._state; } get protocol() { return this._protocol; } get extensions() { return this._ext; } get bufferedAmount() { return 0; }
    send(data) {
      if (this._state === 0) fail('InvalidStateError');
      if (this._state !== 1) return;
      if (data instanceof Blob) N.say(this._n, 'bytes', toByteString(data._bytes));
      else if (data instanceof ArrayBuffer || ArrayBuffer.isView(data)) N.say(this._n, 'bytes', toByteString(bytesOf(data)));
      else N.say(this._n, 'text', String(data));
    }
    close(code, reason) {
      if (code !== undefined && code !== 1000 && !(code >= 3000 && code <= 4999)) fail('InvalidAccessError');
      reason = reason === undefined ? '' : String(reason);
      if (utf8Encode(reason).length > 123) fail('SyntaxError', 'The reason is too long');
      if (this._state >= 2) return;
      this._state = 2;
      N.say(this._n, 'close', code === undefined ? (reason ? '1000' : '1005') : String(code), reason);
    }
    _heard(m) {
      if (m[1] === 'open') { if (this._state === 0) { this._state = 1; this._protocol = m[2]; this._ext = m[3]; dispatch(this, new Event('open')); } return; }
      if (m[1] === 'close') {
        sockets.delete(this._n);
        this._state = 3;
        if (!m[4]) dispatch(this, new Event('error'));
        dispatch(this, new CloseEvent('close', { code: m[2], reason: m[4] ? m[3] : '', wasClean: m[4] }));
        return;
      }
      if (this._state !== 1) return;
      let data = m[2];
      if (m[1] === 'bytes') { const b = fromByteString(data); data = this.binaryType === 'arraybuffer' ? b.slice().buffer : new Blob([b]); }
      dispatch(this, new MessageEvent('message', { data, origin: N.urlParse(this._url)[9] }));
    }
  }
  handlerProp(WebSocket, ['open', 'message', 'error', 'close']);
  for (const [k, v] of [['CONNECTING', 0], ['OPEN', 1], ['CLOSING', 2], ['CLOSED', 3]]) { WebSocket[k] = v; WebSocket.prototype[k] = v; }
  def(g, 'WebSocket', WebSocket); def(g, 'CloseEvent', CloseEvent);
  // ---------------------------------------------------------------- EventSource
  class EventSource extends EventTarget {
    constructor(url, init) {
      super();
      const u = N.urlParse(String(url), homeBase());
      if (u === null) fail('SyntaxError', 'Invalid URL');
      def(this, '_url', u[0]); def(this, '_cred', !!(init && init.withCredentials)); def(this, '_state', 0);
      def(this, '_last', ''); def(this, '_retry', 3000); def(this, '_n', 0); def(this, '_timer', 0); def(this, '_origin', u[9]);
      for (const k of ['_buf', '_data', '_type', '_id']) def(this, k, '');
      sources.set(this, askingFor());
      def(this, '_cr', false); def(this, '_bom', true);
      const mixed = location.protocol === 'https:' && u[0].startsWith('http:') && !/^(localhost|127\.0\.0\.1)$/.test(u[4]);
      if (mixed || !/^https?:/.test(u[0]) || (cspOn && !cspAsk('connect', u[0]))) this._timer = addTimer(() => this._heard([0, 'close', 1006, '', false]), 0, [], false);
      else this._connect();
    }
    get url() { return this._url; } get readyState() { return this._state; } get withCredentials() { return this._cred; }
    _connect() {
      this._buf = this._data = this._type = ''; this._id = this._last; this._cr = false; this._bom = true;
      this._n = N.listen(this._url, this._last, this._cred);
      sockets.set(this._n, this);
    }
    close() {
      if (this._state === 2) return;
      this._state = 2;
      sources.delete(this);
      clearTimer(this._timer);
      if (this._n) { sockets.delete(this._n); N.say(this._n, 'close', '1000', ''); this._n = 0; }
    }
    _heard(m) {
      if (m[1] === 'open') { this._state = 1; this._origin = N.urlParse(m[2])[9]; dispatch(this, new Event('open')); return; }
      if (m[1] === 'close') {
        sockets.delete(this._n); this._n = 0;
        if (this._state === 2) return;
        // What the server refused stays refused; a stream that only broke off is asked for again.
        this._state = m[4] ? 0 : 2;
        if (this._state === 2) sources.delete(this);
        dispatch(this, new Event('error'));
        if (this._state === 0) this._timer = addTimer(() => { if (this._state === 0) this._connect(); }, this._retry, [], false);
        return;
      }
      if (this._state !== 1) return;
      let text = m[2];
      if (this._cr && text[0] === '\n') text = text.slice(1);
      if (text === '') return;
      this._cr = false;
      if (this._bom) { this._bom = false; if (text[0] === '\uFEFF') text = text.slice(1); }
      this._buf += text;
      const ends = /\r\n|\n|\r/g;
      let from = 0, hit;
      while ((hit = ends.exec(this._buf)) !== null) {
        const line = this._buf.slice(from, hit.index);
        from = ends.lastIndex;
        // The other half of this line's end may be still to come.
        if (hit[0] === '\r' && from === this._buf.length) this._cr = true;
        this._line(line);
        if (this._state !== 1) return;
      }
      this._buf = this._buf.slice(from);
    }
    _line(line) {
      if (line === '') {
        this._last = this._id;
        const data = this._data, type = this._type || 'message';
        this._data = this._type = '';
        if (data !== '') dispatch(this, new MessageEvent(type, { data: data.slice(0, -1), origin: this._origin, lastEventId: this._last }));
        return;
      }
      const colon = line.indexOf(':');
      if (colon === 0) return;
      const field = colon < 0 ? line : line.slice(0, colon);
      let value = colon < 0 ? '' : line.slice(colon + 1);
      if (value[0] === ' ') value = value.slice(1);
      if (field === 'event') this._type = value;
      else if (field === 'data') this._data += value + '\n';
      else if (field === 'id') { if (!value.includes('\0')) this._id = value; }
      else if (field === 'retry') { if (/^\d+$/.test(value)) this._retry = +value; }
    }
  }
  handlerProp(EventSource, ['open', 'message', 'error']);
  for (const [k, v] of [['CONNECTING', 0], ['OPEN', 1], ['CLOSED', 2]]) { EventSource[k] = v; EventSource.prototype[k] = v; }
  def(g, 'EventSource', EventSource);
  // ---------------------------------------------------------------- geometry
  class DOMPointReadOnly {
    constructor(x, y, z, w) { this._p = [x === undefined ? 0 : +x, y === undefined ? 0 : +y, z === undefined ? 0 : +z, w === undefined ? 1 : +w]; }
    get x() { return this._p[0]; } get y() { return this._p[1]; } get z() { return this._p[2]; } get w() { return this._p[3]; }
    static fromPoint(p) { p = p || {}; return new this(p.x, p.y, p.z, p.w); }
    matrixTransform(m) { return DOMMatrix.fromMatrix(m).transformPoint(this); }
    toJSON() { return { x: this.x, y: this.y, z: this.z, w: this.w }; }
  }
  class DOMPoint extends DOMPointReadOnly {
    get x() { return this._p[0]; } set x(v) { this._p[0] = +v; } get y() { return this._p[1]; } set y(v) { this._p[1] = +v; }
    get z() { return this._p[2]; } set z(v) { this._p[2] = +v; } get w() { return this._p[3]; } set w(v) { this._p[3] = +v; }
  }
  // Column by column, as m11, m12, ... m44.
  const mul4 = (a, b) => { const o = new Array(16); for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) o[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3]; return o; };
  const flat6 = (v) => [v[0], v[1], 0, 0, v[2], v[3], 0, 0, 0, 0, 1, 0, v[4], v[5], 0, 1];
  function inverse4(m) {
    // Gauss-Jordan on rows of [m | identity]; which way round the matrix is stored does not matter.
    const a = [0, 1, 2, 3].map((r) => m.slice(r * 4, r * 4 + 4).concat([0, 1, 2, 3].map((c) => +(c === r))));
    for (let i = 0; i < 4; i++) {
      let p = i;
      for (let r = i + 1; r < 4; r++) if (Math.abs(a[r][i]) > Math.abs(a[p][i])) p = r;
      if (!a[p][i]) return null;
      const t = a[p]; a[p] = a[i]; a[i] = t;
      const d = t[i];
      for (let c = 0; c < 8; c++) t[c] /= d;
      for (let r = 0; r < 4; r++) if (r !== i) { const k = a[r][i]; if (k) for (let c = 0; c < 8; c++) a[r][c] -= k * t[c]; }
    }
    return a.reduce((o, r) => o.concat(r.slice(4)), []);
  }
  const rad = Math.PI / 180;
  function cssMatrix(text) {
    let m = flat6([1, 0, 0, 1, 0, 0]), two = true;
    if (text.trim() === '' || text.trim() === 'none') return [m, two];
    const list = text.match(/[a-z0-9]+\([^)]*\)/gi);
    if (!list) fail('SyntaxError', 'Not a transform: ' + text);
    for (const f of list) {
      const name = lower(f.slice(0, f.indexOf('(')));
      const v = f.slice(f.indexOf('(') + 1, -1).split(',').map((x) => { const n = parseFloat(x); return /grad\s*$/.test(x) ? n * 0.9 : /rad\s*$/.test(x) ? n / rad : /turn\s*$/.test(x) ? n * 360 : n; });
      const t = new DOMMatrix();
      if (name === 'matrix') t._m = flat6(v); else if (name === 'matrix3d') { t._m = v; t._2d = false; } else if (name === 'translate' || name === 'translate3d') t.translateSelf(v[0], v[1], v[2]);
      else if (name === 'translatex') t.translateSelf(v[0]); else if (name === 'translatey') t.translateSelf(0, v[0]); else if (name === 'translatez') t.translateSelf(0, 0, v[0]);
      else if (name === 'scale') t.scaleSelf(v[0], v[1]); else if (name === 'scale3d') t.scaleSelf(v[0], v[1], v[2]); else if (name === 'scalex') t.scaleSelf(v[0], 1); else if (name === 'scaley') t.scaleSelf(1, v[0]);
      else if (name === 'rotate' || name === 'rotatez') t.rotateSelf(v[0]); else if (name === 'rotatex') t.rotateSelf(v[0], 0, 0); else if (name === 'rotatey') t.rotateSelf(0, v[0], 0); else if (name === 'rotate3d') t.rotateAxisAngleSelf(v[0], v[1], v[2], v[3]);
      else if (name === 'skewx') t.skewXSelf(v[0]); else if (name === 'skewy') t.skewYSelf(v[0]); else if (name === 'skew') t.multiplySelf(new DOMMatrix([1, Math.tan((v[1] || 0) * rad), Math.tan(v[0] * rad), 1, 0, 0]));
      else fail('SyntaxError', 'Not a transform: ' + text);
      m = mul4(m, t._m); two = two && t._2d;
    }
    return [m, two];
  }
  class DOMMatrixReadOnly {
    constructor(init) {
      let m = flat6([1, 0, 0, 1, 0, 0]), two = true;
      if (typeof init === 'string') [m, two] = cssMatrix(init);
      else if (init !== undefined && init !== null) {
        const v = Array.from(init, Number);
        if (v.length === 6) m = flat6(v); else if (v.length === 16) { m = v; two = false; } else throw new TypeError('A matrix has 6 or 16 numbers');
      }
      def(this, '_m', m); def(this, '_2d', two);
    }
    static fromMatrix(o) {
      if (o instanceof DOMMatrixReadOnly) { const r = new this(); r._m = o._m.slice(); r._2d = o._2d; return r; }
      o = o || {};
      const pick = (a, b, d) => (o[a] !== undefined ? +o[a] : o[b] !== undefined ? +o[b] : d);
      const r = new this([pick('a', 'm11', 1), pick('b', 'm12', 0), pick('c', 'm21', 0), pick('d', 'm22', 1), pick('e', 'm41', 0), pick('f', 'm42', 0)]);
      for (const [k, i] of [['m13', 2], ['m14', 3], ['m23', 6], ['m24', 7], ['m31', 8], ['m32', 9], ['m33', 10], ['m34', 11], ['m43', 14], ['m44', 15]]) if (o[k] !== undefined && +o[k] !== r._m[i]) { r._m[i] = +o[k]; r._2d = false; }
      return r;
    }
    static fromFloat32Array(a) { return new this(a); }
    static fromFloat64Array(a) { return new this(a); }
    get is2D() { return this._2d; }
    get isIdentity() { return this._m.every((v, i) => v === (i % 5 === 0 ? 1 : 0)); }
    multiply(o) { return DOMMatrix.fromMatrix(this).multiplySelf(o); }
    translate(x, y, z) { return DOMMatrix.fromMatrix(this).translateSelf(x, y, z); }
    scale(...a) { return DOMMatrix.fromMatrix(this).scaleSelf(...a); }
    scale3d(s, x, y, z) { return DOMMatrix.fromMatrix(this).scale3dSelf(s, x, y, z); }
    rotate(x, y, z) { return DOMMatrix.fromMatrix(this).rotateSelf(x, y, z); }
    rotateFromVector(x, y) { return DOMMatrix.fromMatrix(this).rotateFromVectorSelf(x, y); }
    rotateAxisAngle(x, y, z, a) { return DOMMatrix.fromMatrix(this).rotateAxisAngleSelf(x, y, z, a); }
    skewX(a) { return DOMMatrix.fromMatrix(this).skewXSelf(a); }
    skewY(a) { return DOMMatrix.fromMatrix(this).skewYSelf(a); }
    flipX() { return this.multiply(new DOMMatrix([-1, 0, 0, 1, 0, 0])); }
    flipY() { return this.multiply(new DOMMatrix([1, 0, 0, -1, 0, 0])); }
    inverse() { return DOMMatrix.fromMatrix(this).invertSelf(); }
    transformPoint(p) { p = p || {}; const m = this._m, x = p.x === undefined ? 0 : +p.x, y = p.y === undefined ? 0 : +p.y, z = p.z === undefined ? 0 : +p.z, w = p.w === undefined ? 1 : +p.w; const at = (i) => m[i] * x + m[4 + i] * y + m[8 + i] * z + m[12 + i] * w; return new DOMPoint(at(0), at(1), at(2), at(3)); }
    toFloat32Array() { return new Float32Array(this._m); }
    toFloat64Array() { return new Float64Array(this._m); }
    toJSON() { const o = { a: this.a, b: this.b, c: this.c, d: this.d, e: this.e, f: this.f }; for (let i = 0; i < 16; i++) o['m' + ((i >> 2) + 1) + ((i & 3) + 1)] = this._m[i]; o.is2D = this.is2D; o.isIdentity = this.isIdentity; return o; }
    toString() { return this._2d ? `matrix(${this.a}, ${this.b}, ${this.c}, ${this.d}, ${this.e}, ${this.f})` : `matrix3d(${this._m.join(', ')})`; }
  }
  class DOMMatrix extends DOMMatrixReadOnly {
    multiplySelf(o) { const m = DOMMatrixReadOnly.fromMatrix(o); this._m = mul4(this._m, m._m); this._2d = this._2d && m._2d; return this; }
    preMultiplySelf(o) { const m = DOMMatrixReadOnly.fromMatrix(o); this._m = mul4(m._m, this._m); this._2d = this._2d && m._2d; return this; }
    translateSelf(x, y, z) { const t = flat6([1, 0, 0, 1, +(x || 0), +(y || 0)]); t[14] = +(z || 0); this._m = mul4(this._m, t); if (z) this._2d = false; return this; }
    scaleSelf(x, y, z, ox, oy, oz) {
      x = x === undefined ? 1 : +x; y = y === undefined ? x : +y; z = z === undefined ? 1 : +z;
      this.translateSelf(ox, oy, oz);
      const t = flat6([x, 0, 0, y, 0, 0]); t[10] = z; this._m = mul4(this._m, t);
      if (z !== 1) this._2d = false;
      return this.translateSelf(-(ox || 0), -(oy || 0), -(oz || 0));
    }
    scale3dSelf(s, x, y, z) { s = s === undefined ? 1 : +s; return this.scaleSelf(s, s, s, x, y, z); }
    rotateSelf(x, y, z) {
      if (y === undefined && z === undefined) { z = x; x = 0; y = 0; }
      if (z) this.rotateAxisAngleSelf(0, 0, 1, +z);
      if (y) this.rotateAxisAngleSelf(0, 1, 0, +y);
      if (x) this.rotateAxisAngleSelf(1, 0, 0, +x);
      return this;
    }
    rotateFromVectorSelf(x, y) { return x || y ? this.rotateSelf(Math.atan2(y || 0, x || 0) / rad) : this; }
    rotateAxisAngleSelf(x, y, z, a) {
      const l = Math.hypot(x || 0, y || 0, z || 0);
      if (!l) return this;
      x = (x || 0) / l; y = (y || 0) / l; z = (z || 0) / l;
      const s = Math.sin((a || 0) * rad), c = Math.cos((a || 0) * rad), k = 1 - c;
      this._m = mul4(this._m, [x * x * k + c, x * y * k + z * s, x * z * k - y * s, 0, x * y * k - z * s, y * y * k + c, y * z * k + x * s, 0, x * z * k + y * s, y * z * k - x * s, z * z * k + c, 0, 0, 0, 0, 1]);
      if (x || y) this._2d = false;
      return this;
    }
    skewXSelf(a) { return this.multiplySelf(new DOMMatrix([1, 0, Math.tan((a || 0) * rad), 1, 0, 0])); }
    skewYSelf(a) { return this.multiplySelf(new DOMMatrix([1, Math.tan((a || 0) * rad), 0, 1, 0, 0])); }
    invertSelf() { const m = inverse4(this._m); if (m) this._m = m; else { this._m = new Array(16).fill(NaN); this._2d = false; } return this; }
    setMatrixValue(t) { [this._m, this._2d] = cssMatrix(String(t)); return this; }
  }
  for (let i = 0; i < 16; i++) {
    const names = ['m' + ((i >> 2) + 1) + ((i & 3) + 1)], short = { 0: 'a', 1: 'b', 4: 'c', 5: 'd', 12: 'e', 13: 'f' }[i];
    if (short) names.push(short);
    const get = function () { return this._m[i]; };
    for (const n of names) {
      Object.defineProperty(DOMMatrixReadOnly.prototype, n, { configurable: true, enumerable: true, get });
      Object.defineProperty(DOMMatrix.prototype, n, { configurable: true, enumerable: true, get, set(v) { this._m[i] = +v; if (!short && +v !== (i % 5 === 0 ? 1 : 0)) this._2d = false; } });
    }
  }
  // ---------------------------------------------------------------- canvas
  // The numbers and words that say what to do are those of canvas.rs.
  let loose = 2 ** 40;
  const lost = typeof FinalizationRegistry === 'function' ? new FinalizationRegistry((id) => N.cv(id, 1)) : null;
  function newSurface(owner, w, h) { const id = loose++; N.cv(id, 0, w, h); if (lost) lost.register(owner, id); return id; }
  class ImageData {
    constructor(a, b, c, d) {
      let data, w, h, opts;
      if (typeof a === 'object' && a !== null) {
        if (!(a instanceof Uint8ClampedArray)) throw new TypeError('Not a Uint8ClampedArray');
        data = a; w = b >>> 0; opts = d;
        if (!data.length || data.length % 4) fail('InvalidStateError');
        if (!w || (data.length / 4) % w) fail('IndexSizeError');
        h = data.length / 4 / w;
        if (c !== undefined && c >>> 0 !== h) fail('IndexSizeError');
      } else {
        w = a >>> 0; h = b >>> 0; opts = c;
        if (!w || !h) fail('IndexSizeError');
        data = new Uint8ClampedArray(w * h * 4);
      }
      for (const [k, v] of [['width', w], ['height', h], ['data', data], ['colorSpace', (opts && opts.colorSpace) || 'srgb']]) Object.defineProperty(this, k, { value: v, enumerable: true });
    }
  }
  const gradients = new WeakMap();
  class CanvasGradient {
    constructor() { throw new TypeError('Illegal constructor'); }
    addColorStop(at, color) {
      const me = gradients.get(this);
      at = +at;
      if (!Number.isFinite(at)) throw new TypeError('Not a number');
      if (at < 0 || at > 1) fail('IndexSizeError');
      if (N.cvs(sample(), 0, String(color)) === null) fail('SyntaxError', 'Not a colour: ' + color);
      me.stops += at + ' ' + String(color).replace(/\n/g, ' ') + '\n';
      me.ver++;
    }
  }
  class CanvasPattern { constructor() { throw new TypeError('Illegal constructor'); } setTransform(m) { const o = gradients.get(this); o.m = DOMMatrixReadOnly.fromMatrix(m); o.ver++; } }
  // A small surface to try colours on.
  let sampleId = 0;
  function sample() { if (!sampleId) { sampleId = loose++; N.cv(sampleId, 0, 1, 1); } return sampleId; }
  function gradient(nums) {
    if (!nums.every((v) => Number.isFinite(v))) throw new TypeError('Not a number');
    const o = Object.create(CanvasGradient.prototype);
    gradients.set(o, { nums, stops: '', ver: 0 });
    return o;
  }
  // What a picture is drawn from: [on a canvas?, id, w, h], or null while there is nothing to draw.
  function pictureOf(src) {
    if (src instanceof ifaces.HTMLImageElement) {
      const st = N.image(src[ID]);
      if (st[0] === 3) fail('InvalidStateError', 'The image is broken');
      return st[0] === 2 ? [false, src[ID], st[1], st[2]] : null;
    }
    if (src instanceof ifaces.HTMLCanvasElement) { surfaceOf(src); src = src._cv; if (!src.w || !src.h) fail('InvalidStateError', 'The canvas is empty'); return [true, src.id, src.w, src.h]; }
    if (src instanceof OffscreenCanvas || src instanceof ImageBitmap) { if (!src._cv.w || !src._cv.h) fail('InvalidStateError', 'Nothing to draw'); return [true, src._cv.id, src._cv.w, src._cv.h]; }
    if (src instanceof ifaces.HTMLVideoElement) return null;
    throw new TypeError('Not something that can be drawn');
  }
  const M = Math;
  // The calls that make paths; the same for contexts and Path2D, which only differ in where they go.
  const pathCalls = {
    closePath() { this._p(29); },
    moveTo(x, y) { this._p(21, +x, +y); },
    lineTo(x, y) { this._p(22, +x, +y); },
    quadraticCurveTo(a, b, x, y) { this._p(23, +a, +b, +x, +y); },
    bezierCurveTo(a, b, c, d, x, y) { this._p(24, +a, +b, +c, +d, +x, +y); },
    arc(x, y, r, a, b, back) { if (+r < 0) fail('IndexSizeError', 'The radius is negative'); this._p(25, +x, +y, +r, +a, +b, back ? 1 : 0); },
    arcTo(a, b, c, d, r) { if (+r < 0) fail('IndexSizeError', 'The radius is negative'); this._p(26, +a, +b, +c, +d, +r); },
    ellipse(x, y, rx, ry, t, a, b, back) { if (+rx < 0 || +ry < 0) fail('IndexSizeError', 'The radius is negative'); this._p(27, +x, +y, +rx, +ry, +t, +a, +b, back ? 1 : 0); },
    rect(x, y, w, h) { this._p(28, +x, +y, +w, +h); },
    roundRect(x, y, w, h, radii) {
      let r = radii === undefined ? [0] : typeof radii === 'object' && radii !== null && typeof radii[Symbol.iterator] === 'function' ? Array.from(radii) : [radii];
      if (r.length < 1 || r.length > 4) throw new RangeError('One to four radii');
      r = r.map((v) => (typeof v === 'object' && v !== null ? [+(v.x || 0), +(v.y || 0)] : [+v, +v]));
      if (r.some((v) => v[0] < 0 || v[1] < 0)) throw new RangeError('A radius is negative');
      const [a, b = a, c = a, d = b] = r;
      this._p(30, +x, +y, +w, +h, ...a, ...b, ...c, ...d);
    },
  };
  class Path2D {
    constructor(from) {
      def(this, '_ops', from instanceof Path2D ? from._ops.slice() : from === undefined ? [] : [[9, String(from)]]);
    }
    _p(...a) { this._ops.push(a); }
    addPath(path, m) {
      if (!(path instanceof Path2D)) throw new TypeError('Not a Path2D');
      const t = DOMMatrixReadOnly.fromMatrix(m), list = path._ops.slice();
      this._ops.push([33, t.a, t.b, t.c, t.d, t.e, t.f], ...list, [34]);
    }
  }
  const states = () => ({ fill: '#000000', stroke: '#000000', lineWidth: 1, lineCap: 'butt', lineJoin: 'miter', miterLimit: 10, dash: [], lineDashOffset: 0, globalAlpha: 1, globalCompositeOperation: 'source-over', shadowColor: 'rgba(0, 0, 0, 0)', shadowBlur: 0, shadowOffsetX: 0, shadowOffsetY: 0, imageSmoothingEnabled: true, imageSmoothingQuality: 'low', font: '10px sans-serif', textAlign: 'start', textBaseline: 'alphabetic', direction: 'ltr', letterSpacing: '0px' });
  class Context2D {
    constructor(key, canvas, cv, opts) {
      if (key !== ID) throw new TypeError('Illegal constructor');
      def(this, '_c', canvas); def(this, '_cv', cv); def(this, '_s', states()); def(this, '_stack', []); def(this, '_sent', [null, 0, null, 0]);
      def(this, '_opts', { alpha: !opts || opts.alpha !== false, colorSpace: 'srgb', desynchronized: false, willReadFrequently: !!(opts && opts.willReadFrequently) });
    }
    _p(...a) { N.cv(this._cv.id, ...a); }
    get canvas() { return this._c; }
    getContextAttributes() { return Object.assign({}, this._opts); }
    save() { this._stack.push([Object.assign({}, this._s), this._sent.slice()]); N.cv(this._cv.id, 2); }
    restore() { const s = this._stack.pop(); if (s) { [this._s, this._sent] = s; N.cv(this._cv.id, 3); } }
    reset() { this._s = states(); this._stack.length = 0; this._sent = [null, 0, null, 0]; N.cv(this._cv.id, 48); }
    isContextLost() { return false; }
    scale(x, y) { N.cv(this._cv.id, 5, +x, 0, 0, +y, 0, 0); }
    rotate(a) { a = +a; N.cv(this._cv.id, 5, M.cos(a), M.sin(a), -M.sin(a), M.cos(a), 0, 0); }
    translate(x, y) { N.cv(this._cv.id, 5, 1, 0, 0, 1, +x, +y); }
    transform(a, b, c, d, e, f) { N.cv(this._cv.id, 5, +a, +b, +c, +d, +e, +f); }
    setTransform(a, b, c, d, e, f) { if (arguments.length < 2) { const m = DOMMatrixReadOnly.fromMatrix(a); N.cv(this._cv.id, 4, m.a, m.b, m.c, m.d, m.e, m.f); } else N.cv(this._cv.id, 4, +a, +b, +c, +d, +e, +f); }
    getTransform() { return new DOMMatrix(JSON.parse(N.cvs(this._cv.id, 15, ''))); }
    resetTransform() { N.cv(this._cv.id, 4, 1, 0, 0, 1, 0, 0); }
    // Gradients and patterns can change after they were chosen.
    _ink(which) {
      const v = which ? this._s.stroke : this._s.fill;
      if (typeof v === 'string') return;
      const o = gradients.get(v), sent = this._sent;
      if (sent[which * 2] === v && sent[which * 2 + 1] === o.ver) return;
      sent[which * 2] = v; sent[which * 2 + 1] = o.ver;
      if (o.nums) N.cvs(this._cv.id, 10, o.stops, which, ...o.nums);
      else { const m = o.m; N.cvPattern(this._cv.id, which, o.pic[0], o.pic[1], o.rx, o.ry, ...(m ? [m.a, m.b, m.c, m.d, m.e, m.f] : [])); }
    }
    _setInk(which, v) {
      const name = which ? 'stroke' : 'fill';
      if (v instanceof CanvasGradient || v instanceof CanvasPattern) { this._s[name] = v; this._sent[which * 2] = null; return; }
      const c = N.cvs(this._cv.id, which, String(v));
      if (c !== null) { this._s[name] = c; this._sent[which * 2] = null; }
    }
    get fillStyle() { return this._s.fill; } set fillStyle(v) { if (v !== this._s.fill) this._setInk(0, v); }
    get strokeStyle() { return this._s.stroke; } set strokeStyle(v) { if (v !== this._s.stroke) this._setInk(1, v); }
    get font() { return this._s.font; } set font(v) { const f = N.cvs(this._cv.id, 6, String(v)); if (f !== null) this._s.font = f; }
    get direction() { return this._s.direction; } set direction(v) { if (v === 'ltr' || v === 'rtl' || v === 'inherit') this._s.direction = v; }
    get imageSmoothingQuality() { return this._s.imageSmoothingQuality; } set imageSmoothingQuality(v) { if (v === 'low' || v === 'medium' || v === 'high') this._s.imageSmoothingQuality = v; }
    get imageSmoothingEnabled() { return this._s.imageSmoothingEnabled; } set imageSmoothingEnabled(v) { this._s.imageSmoothingEnabled = !!v; N.cv(this._cv.id, 11, v ? 1 : 0); }
    get letterSpacing() { return this._s.letterSpacing; } set letterSpacing(v) { if (N.cvs(this._cv.id, 17, String(v)) !== null) this._s.letterSpacing = String(v); }
    setLineDash(list) { let d = Array.from(list, Number); if (d.some((v) => !(v >= 0 && v < Infinity))) return; if (d.length % 2) d = d.concat(d); this._s.dash = d; if (d.length <= 14) N.cv(this._cv.id, 15, ...d); }
    getLineDash() { return this._s.dash.slice(); }
    beginPath() { N.cv(this._cv.id, 20); }
    // Do something with a Path2D as if it were the current path.
    _with(path, then) {
      const id = this._cv.id;
      N.cv(id, 31);
      for (const o of path._ops) if (o[0] === 9) N.cvs(id, 9, o[1]); else N.cv(id, ...o);
      const got = then();
      N.cv(id, 32);
      return got;
    }
    _rule(r) { if (r !== undefined && r !== 'nonzero' && r !== 'evenodd') throw new TypeError('Not a fill rule: ' + r); return r === 'evenodd' ? 1 : 0; }
    fill(a, b) { this._ink(0); if (a instanceof Path2D) this._with(a, () => N.cv(this._cv.id, 40, this._rule(b))); else N.cv(this._cv.id, 40, this._rule(a)); }
    stroke(p) { this._ink(1); if (p instanceof Path2D) this._with(p, () => N.cv(this._cv.id, 41)); else N.cv(this._cv.id, 41); }
    clip(a, b) { if (a instanceof Path2D) this._with(a, () => N.cv(this._cv.id, 42, this._rule(b))); else N.cv(this._cv.id, 42, this._rule(a)); }
    isPointInPath(a, b, c, d) { return a instanceof Path2D ? this._with(a, () => N.cv(this._cv.id, 43, +b, +c, this._rule(d)) === 1) : N.cv(this._cv.id, 43, +a, +b, this._rule(c)) === 1; }
    isPointInStroke(a, b, c) { return a instanceof Path2D ? this._with(a, () => N.cv(this._cv.id, 44, +b, +c) === 1) : N.cv(this._cv.id, 44, +a, +b) === 1; }
    fillRect(x, y, w, h) { if (typeof this._s.fill !== 'string') this._ink(0); N.cv(this._cv.id, 45, +x, +y, +w, +h); }
    strokeRect(x, y, w, h) { this._ink(1); N.cv(this._cv.id, 46, +x, +y, +w, +h); }
    clearRect(x, y, w, h) { N.cv(this._cv.id, 47, +x, +y, +w, +h); }
    fillText(t, x, y, w) { this._ink(0); N.cvs(this._cv.id, 12, String(t), +x, +y, ...(w === undefined ? [] : [+w])); }
    strokeText(t, x, y, w) { this._ink(1); N.cvs(this._cv.id, 13, String(t), +x, +y, ...(w === undefined ? [] : [+w])); }
    measureText(t) {
      const v = JSON.parse(N.cvs(this._cv.id, 14, String(t))), o = Object.create(TextMetrics.prototype);
      ['width', 'actualBoundingBoxLeft', 'actualBoundingBoxRight', 'actualBoundingBoxAscent', 'actualBoundingBoxDescent', 'fontBoundingBoxAscent', 'fontBoundingBoxDescent'].forEach((k, i) => def(o, '_' + k, v[i]));
      return o;
    }
    createLinearGradient(a, b, c, d) { return gradient([0, +a, +b, +c, +d]); }
    createRadialGradient(a, b, r, c, d, s) { if (+r < 0 || +s < 0) fail('IndexSizeError', 'The radius is negative'); return gradient([1, +a, +b, +r, +c, +d, +s]); }
    createConicGradient(t, x, y) { return gradient([2, +t, +x, +y]); }
    createPattern(src, how) {
      how = how === null || how === '' || how === undefined ? 'repeat' : String(how);
      if (!/^(repeat|repeat-x|repeat-y|no-repeat)$/.test(how)) fail('SyntaxError', 'Not a repetition: ' + how);
      let pic = pictureOf(src);
      if (!pic) return null;
      // A canvas goes on changing; the pattern does not.
      const o = Object.create(CanvasPattern.prototype);
      if (pic[0]) { const id = newSurface(o, pic[2], pic[3]); N.cvDraw(id, true, pic[1], 0, 0); pic = [true, id]; }
      gradients.set(o, { pic, rx: how === 'repeat' || how === 'repeat-x', ry: how === 'repeat' || how === 'repeat-y', m: null, ver: 0 });
      return o;
    }
    drawImage(src, ...n) {
      if (n.length !== 2 && n.length !== 4 && n.length !== 8) throw new TypeError('drawImage takes 3, 5 or 9 arguments');
      const pic = pictureOf(src);
      if (pic) N.cvDraw(this._cv.id, pic[0], pic[1], ...n.map(Number));
    }
    createImageData(a, b) { return a instanceof ImageData ? new ImageData(a.width, a.height) : new ImageData(M.abs(M.trunc(+a)), M.abs(M.trunc(+b))); }
    getImageData(x, y, w, h) {
      [x, y, w, h] = [x, y, w, h].map((v) => M.trunc(+v));
      if (![x, y, w, h].every(Number.isFinite)) throw new TypeError('Not a number');
      if (!w || !h) fail('IndexSizeError');
      if (w < 0) { x += w; w = -w; }
      if (h < 0) { y += h; h = -h; }
      if (w * h > 2 ** 28) throw new RangeError('Too large');
      const got = N.cvRead(this._cv.id, x, y, w, h);
      if (got === null) fail('SecurityError', 'The canvas has been tainted by cross-origin data');
      return new ImageData(new Uint8ClampedArray(got), w, h);
    }
    putImageData(d, x, y, dx, dy, dw, dh) {
      if (!(d instanceof ImageData)) throw new TypeError('Not an ImageData');
      if (dx === undefined) { dx = 0; dy = 0; dw = d.width; dh = d.height; }
      if (dw < 0) { dx += dw; dw = -dw; }
      if (dh < 0) { dy += dh; dh = -dh; }
      const a = d.data, buf = a.byteOffset || a.buffer.byteLength !== a.length ? a.slice().buffer : a.buffer;
      N.cvWrite(this._cv.id, buf, d.width, M.trunc(x), M.trunc(y), dx, dy, dx + dw, dy + dh);
    }
    drawFocusIfNeeded(a, b) {
      const el = b || a;
      if (!(el instanceof Element)) throw new TypeError('Not an element');
      if (document.activeElement !== el || !this._c.contains || !this._c.contains(el)) return;
      const ring = () => { this.save(); this.strokeStyle = '#1a73e8'; this.lineWidth = 2; this.setLineDash([]); this.stroke(); this.restore(); };
      if (b) this._with(a, ring); else ring();
    }
  }
  for (const k in pathCalls) { def(Path2D.prototype, k, pathCalls[k]); def(Context2D.prototype, k, pathCalls[k]); }
  for (const [k, code, ok] of [['lineWidth', 8, (v) => v > 0], ['miterLimit', 9, (v) => v > 0], ['lineDashOffset', 10, () => true], ['globalAlpha', 7, (v) => v >= 0 && v <= 1], ['shadowBlur', 12, (v) => v >= 0], ['shadowOffsetX', 13, () => true], ['shadowOffsetY', 14, () => true]])
    Object.defineProperty(Context2D.prototype, k, { configurable: true, enumerable: true, get() { return this._s[k]; }, set(v) { v = +v; if (Number.isFinite(v) && ok(v)) { this._s[k] = v; N.cv(this._cv.id, code, v); } } });
  for (const [k, code] of [['shadowColor', 2], ['lineCap', 3], ['lineJoin', 4], ['globalCompositeOperation', 5], ['textAlign', 7], ['textBaseline', 8]])
    Object.defineProperty(Context2D.prototype, k, { configurable: true, enumerable: true, get() { return this._s[k]; }, set(v) { v = N.cvs(this._cv.id, code, String(v)); if (v !== null) this._s[k] = v; } });
  class TextMetrics { constructor() { throw new TypeError('Illegal constructor'); } }
  for (const k of ['width', 'actualBoundingBoxLeft', 'actualBoundingBoxRight', 'actualBoundingBoxAscent', 'actualBoundingBoxDescent', 'fontBoundingBoxAscent', 'fontBoundingBoxDescent']) Object.defineProperty(TextMetrics.prototype, k, { configurable: true, enumerable: true, get() { return this['_' + k]; } });
  class CanvasRenderingContext2D extends Context2D {}
  class OffscreenCanvasRenderingContext2D extends Context2D {}
  // Shows pictures made elsewhere, without a copy of its own calls.
  class ImageBitmapRenderingContext {
    constructor(key, canvas, cv) { if (key !== ID) throw new TypeError('Illegal constructor'); def(this, '_c', canvas); def(this, '_cv', cv); }
    get canvas() { return this._c; }
    transferFromImageBitmap(b) {
      N.cv(this._cv.id, 47, 0, 0, this._cv.w, this._cv.h);
      if (b === null) return;
      if (!(b instanceof ImageBitmap) || !b._cv.w) fail('InvalidStateError');
      N.cvDraw(this._cv.id, true, b._cv.id, 0, 0, this._cv.w, this._cv.h);
      b.close();
    }
  }
  function contextOf(canvas, cv, kind, opts, Kind2D) {
    kind = String(kind);
    if (cv.kind) return cv.kind === kind ? cv.ctx : null;
    if (kind === '2d') cv.ctx = new Kind2D(ID, canvas, cv, opts); else if (kind === 'bitmaprenderer') cv.ctx = new ImageBitmapRenderingContext(ID, canvas, cv); else return null;
    cv.kind = kind;
    return cv.ctx;
  }
  function resize(cv, w, h) {
    cv.w = w; cv.h = h;
    N.cv(cv.id, 0, w, h);
    if (cv.kind === '2d') { cv.ctx._s = states(); cv.ctx._stack.length = 0; cv.ctx._sent = [null, 0, null, 0]; }
  }
  const sideOf = (el, name, or) => { const m = /^\s*\+?(\d+)/.exec(el.getAttribute(name) || ''); return m && +m[1] < 2 ** 31 ? +m[1] : or; };
  function surfaceOf(el) {
    if (el._cv) return el._cv;
    const cv = { id: el[ID], w: sideOf(el, 'width', 300), h: sideOf(el, 'height', 150) };
    N.cv(cv.id, 0, cv.w, cv.h);
    def(el, '_cv', cv);
    return cv;
  }
  function canvasResized(el) { if (el._cv) resize(el._cv, sideOf(el, 'width', 300), sideOf(el, 'height', 150)); }
  function fileOf(cv, type, quality) {
    const got = N.cvEncode(cv.id, lower(String(type === undefined ? 'image/png' : type)), typeof quality === 'number' ? quality : -1);
    if (got === false) fail('SecurityError', 'The canvas has been tainted by cross-origin data');
    if (got === null) return null;
    const b = new Blob([], { type: got[0] });
    def(b, '_bytes', new Uint8Array(got[1]));
    return b;
  }
  for (const [name, or] of [['width', 300], ['height', 150]]) Object.defineProperty(ifaces.HTMLCanvasElement.prototype, name, { configurable: true, enumerable: true, get() { return sideOf(this, name, or); }, set(v) { v = v >>> 0; this.setAttribute(name, String(v > 2 ** 31 - 1 ? or : v)); } });
  own('HTMLCanvasElement', {}, {
    // The PDF viewer's own way to the document a canvas shows a page of.
    getContext(kind, opts) { return kind === 'swish-pdf' ? N.pdfAsk(this.getAttribute('data-swish-pdf') || '', String(opts)) : /^(2d|bitmaprenderer)$/.test(kind) ? contextOf(this, surfaceOf(this), kind, opts, CanvasRenderingContext2D) : null; },
    toDataURL(type, quality) {
      const got = N.cvEncode(surfaceOf(this).id, lower(String(type === undefined ? 'image/png' : type)), typeof quality === 'number' ? quality : -1, true);
      if (got === false) fail('SecurityError', 'The canvas has been tainted by cross-origin data');
      return got === null ? 'data:,' : got;
    },
    toBlob(then, type, quality) { if (typeof then !== 'function') throw new TypeError('Not a function'); const b = fileOf(surfaceOf(this), type, quality); addTimer(() => then(b), 0, [], false); },
  });
  class OffscreenCanvas extends EventTarget {
    constructor(w, h) { super(); if (!(w >= 0 && h >= 0)) throw new TypeError('Not a size'); w = M.floor(w); h = M.floor(h); def(this, '_cv', { id: newSurface(this, w, h), w, h }); }
    get width() { return this._cv.w; } set width(v) { resize(this._cv, v >>> 0, this._cv.h); }
    get height() { return this._cv.h; } set height(v) { resize(this._cv, this._cv.w, v >>> 0); }
    getContext(kind, opts) { return contextOf(this, this._cv, kind, opts, OffscreenCanvasRenderingContext2D); }
    convertToBlob(o) { return new Promise((ok, no) => { const b = fileOf(this._cv, o && o.type, o && o.quality); if (b) ok(b); else no(new DOMException('The canvas is empty', 'IndexSizeError')); }); }
    transferToImageBitmap() {
      if (!this._cv.kind) fail('InvalidStateError', 'No context');
      const b = bitmap(this._cv.w, this._cv.h);
      N.cvDraw(b._cv.id, true, this._cv.id, 0, 0);
      N.cv(this._cv.id, 2); N.cv(this._cv.id, 4, 1, 0, 0, 1, 0, 0); N.cv(this._cv.id, 47, 0, 0, this._cv.w, this._cv.h); N.cv(this._cv.id, 3);
      return b;
    }
  }
  class ImageBitmap {
    constructor() { throw new TypeError('Illegal constructor'); }
    get width() { return this._cv.w; } get height() { return this._cv.h; }
    close() { N.cv(this._cv.id, 1); this._cv.w = this._cv.h = 0; }
  }
  function bitmap(w, h) { const b = Object.create(ImageBitmap.prototype); def(b, '_cv', { id: newSurface(b, w, h), w, h }); return b; }
  async function createImageBitmap(src, ...a) {
    const opts = (a.length % 4 ? a.pop() : null) || {};
    if (src instanceof ImageData) { const b = bitmap(src.width, src.height); Context2D.prototype.putImageData.call(b, src, 0, 0); src = b; }
    else if (src instanceof Blob) {
      const b = bitmap(1, 1), size = N.cvDecode(b._cv.id, toByteString(src._bytes));
      if (size === null) fail('InvalidStateError', 'The image cannot be decoded');
      [b._cv.w, b._cv.h] = size; src = b;
    }
    const pic = pictureOf(src);
    if (!pic) fail('InvalidStateError', 'Nothing to draw');
    let [x, y, w, h] = a.length >= 4 ? a.map((v) => M.trunc(v)) : [0, 0, pic[2], pic[3]];
    if (!w || !h) throw new RangeError('Empty');
    if (w < 0) { x += w; w = -w; }
    if (h < 0) { y += h; h = -h; }
    const rw = opts.resizeWidth || (opts.resizeHeight ? M.ceil(w * opts.resizeHeight / h) : w), rh = opts.resizeHeight || (opts.resizeWidth ? M.ceil(h * opts.resizeWidth / w) : h);
    const b = bitmap(rw, rh);
    if (opts.imageOrientation === 'flipY') N.cv(b._cv.id, 4, 1, 0, 0, -1, 0, rh);
    N.cvDraw(b._cv.id, pic[0], pic[1], x, y, w, h, 0, 0, rw, rh);
    return b;
  }
  for (const [k, v] of Object.entries({ DOMPointReadOnly, DOMPoint, DOMMatrixReadOnly, DOMMatrix, WebKitCSSMatrix: DOMMatrix, SVGMatrix: DOMMatrix, SVGPoint: DOMPoint, SVGRect: DOMRect, ImageData, CanvasGradient, CanvasPattern, Path2D, TextMetrics, CanvasRenderingContext2D, OffscreenCanvasRenderingContext2D, ImageBitmapRenderingContext, OffscreenCanvas, ImageBitmap, createImageBitmap })) def(g, k, v);
  // ---------------------------------------------------------------- history
  // The places of the page and of all its frames, in the order they came to be. Those a frame made have the page
  // stay where it is: they say which of its own places (`trailOf`) the frame was at before, and is at then.
  const entries = [{ own: { state: null, url: href } }];
  let entryAt = 0, byHand = false;
  const toJson = JSON.stringify;
  {
    // A page that is come back to finds the state it left.
    const was = N.env('state');
    byHand = was[0] === 'm';
    try { if (was.length > 1) entries[0].own.state = JSON.parse(was.slice(1)); } catch (e) { /* then there is none */ }
  }
  // Tell the window of the place the page is at: a new one (0), or this one changed (1).
  function tellEntry(how) {
    let state = '';
    try { const s = entries[entryAt].own.state; state = s === null ? '' : toJson(s) || ''; } catch (e) { /* what cannot be written is not kept */ }
    N.entry(how, 0, state, byHand ? 1 : 0);
    if (how === 0) N.places(farAbove ? N.places() + 1 : entries.length);
  }
  function addPlace(el, was, now) {
    entries.splice(entryAt + 1);
    entries.push({ own: entries[entryAt].own, el, was, now });
    entryAt++;
    tellEntry(0);
  }
  // Is there nothing so far back or on but places of one frame?
  function onlyOf(el, by) {
    const to = entryAt + by, some = entries.slice(Math.min(to, entryAt) + 1, Math.max(to, entryAt) + 1);
    return to >= 0 && to < entries.length && some.every((e) => e.el === el);
  }
  // Go back or on, for the page itself or a frame; for one that may move no other, `only` if that is all that moves.
  function goBy(by, only) {
    if (only && !onlyOf(only, by)) return;
    if (farAbove) { N.walkUp(by, !!only); return; }
    const to = entryAt + by;
    // Entries this document made itself are walked here; anything further is the window's history.
    if (to < 0 || to >= entries.length) N.historyGo(by); else if (by) walkTo(to);
  }
  // Go to another of the places this document made.
  function walkTo(to) {
    const old = href, e = entries[to].own, by = to - entryAt, own = e !== entries[entryAt].own, moved = new Map();
    for (let i = entryAt + 1; i <= to; i++) if (entries[i].el) moved.set(entries[i].el, entries[i].now);
    for (let i = entryAt; i > to; i--) if (entries[i].el) moved.set(entries[i].el, entries[i].was);
    entryAt = to;
    if (own && e.url !== href && N.setUrl(e.url)) setLocation(e.url);
    N.entry(2, by, '', 0);
    for (const [el, at] of moved) walkFrame(el, at);
    if (!own) return;
    dispatch(g, new PopStateEvent('popstate', { state: e.state }));
    if (old.replace(/#.*$/, '') === href.replace(/#.*$/, '') && old !== href) dispatch(g, new HashChangeEvent('hashchange', { oldURL: old, newURL: href }));
  }
  // The same when the window asks for it: it has the page loaded if there is no such place here.
  g.__hop = function (by) {
    const to = entryAt + by;
    if (to < 0 || to >= entries.length) N.entry(3, by, '', 0); else walkTo(to);
  };
  // The page around this one has it go to a place its document made, or the same document made before it was loaded again.
  g.__place = function (by, url, state) {
    const e = entries[entryAt + by], own = entries[entryAt].own, old = href;
    if (e && (url === '' || e.own.url === url)) { walkTo(entryAt + by); return; }
    if (url === '' || N.urlParse(url, null)[9] !== N.urlParse(href, null)[9]) return;
    own.url = url; own.state = null;
    try { if (state) own.state = JSON.parse(state); } catch (e) { /* then there is none */ }
    if (url !== href && N.setUrl(url)) setLocation(url);
    dispatch(g, new PopStateEvent('popstate', { state: own.state }));
    if (old.replace(/#.*$/, '') === href.replace(/#.*$/, '') && old !== href) dispatch(g, new HashChangeEvent('hashchange', { oldURL: old, newURL: href }));
  };
  // The page around this one shows another part of it.
  g.__part = function (to) { goTo(to); };
  let settling = false;
  function setLocation(u) { href = u; settling = true; try { Object.assign(location, urlParts(u)); } finally { settling = false; } }
  // Assigning to a part of the address goes to the changed address.
  for (const k of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash']) {
    let v = location[k];
    Object.defineProperty(location, k, { get() { return v; }, set(x) {
      if (settling) { v = x; return; }
      const u = new URL(href); u[k] = String(x);
      if (u.href !== href) goTo(u.href);
    }, enumerable: true, configurable: true });
  }
  // Go somewhere: to another part of this document if only the fragment differs, else away.
  function goTo(to, replace, by) {
    outward(by);
    const parts = N.urlParse(...partOf(to, href, { baseURI: document.baseURI || href }));
    if (parts === null) { N.navigate(String(to)); return; }
    const u = parts[0], bare = (s) => s.replace(/#.*$/, '');
    if (/^javascript:/i.test(u)) {
      if (barred(document, 'scripts')) return;
      // Code in an address is code written in the page: its policy has its say.
      try {
        const code = decodeURIComponent(u.slice(11));
        if (!cspOn || cspAsk('script-attr', code)) realEval(code);
      } catch (e) { report(e); }
      return;
    }
    if (u.indexOf('#') < 0 || bare(u) !== bare(href)) { N.navigate(u, !!replace); return; }
    const old = href;
    pushEntry(null, u, replace || u === href);
    const id = decodeURIComponent(u.slice(u.indexOf('#') + 1));
    const at = id && (document.getElementById(id) || document.querySelector('a[name="' + CSS.escape(id) + '"]'));
    if (at) at.scrollIntoView(); else if (!id || id === 'top') windowTo(0);
    if (old !== u) addTimer(() => { dispatch(g, new PopStateEvent('popstate', { state: null })); dispatch(g, new HashChangeEvent('hashchange', { oldURL: old, newURL: u })); }, 0, [], false);
  }
  function pushEntry(state, url, replace) {
    let to = href;
    if (url !== undefined && url !== null) {
      const parts = N.urlParse(String(url), href);
      const own = parts !== null && parts[1] === location.protocol && (/^https?:$/.test(parts[1]) ? parts[9] === location.origin : parts[1] === 'file:' || parts[0].replace(/#.*$/, '') === href.replace(/#.*$/, ''));
      if (!own) fail('SecurityError', 'history entries must stay in the same origin');
      to = parts[0];
    }
    const entry = { state: structuredClone(state === undefined ? null : state), url: to };
    if (replace) Object.assign(entries[entryAt].own, entry); else { entries.splice(entryAt + 1); entries.push({ own: entry }); entryAt++; }
    if (to !== href && N.setUrl(to)) setLocation(to);
    tellEntry(replace ? 1 : 0);
  }
  const history = {
    get length() { return farAbove ? N.places() : entries.length; },
    get state() { return entries[entryAt].own.state; },
    get scrollRestoration() { return byHand ? 'manual' : 'auto'; },
    set scrollRestoration(v) { if (v !== 'auto' && v !== 'manual') return; const was = byHand; byHand = v === 'manual'; if (was !== byHand) tellEntry(1); },
    pushState(state, title, url) { pushEntry(state, url, false); },
    replaceState(state, title, url) { pushEntry(state, url, true); },
    go(delta) {
      delta = delta | 0;
      if (delta === 0) { N.navigate(href, true); return; }
      addTimer(() => goBy(delta, null), 0, [], false);
    },
    back() { this.go(-1); },
    forward() { this.go(1); },
  };
  const win = {
    window: g, self: g, top: farAbove ? farAbove.top : g, parent: farAbove ? farAbove.parent : g, frames: g, document, location, console,
    navigator: { userAgent: N.env('agent'), appName: 'Netscape', appCodeName: 'Mozilla', appVersion: N.env('agent').slice(8), product: 'Gecko', productSub: '20030107',
      platform: { Windows: 'Win32', macOS: 'MacIntel' }[N.env('system')] || 'Linux x86_64', vendor: 'Google Inc.', vendorSub: '', language: 'en-US', languages: ['en-US', 'en'], onLine: true, cookieEnabled: true, javaEnabled() { return false; } },
    screen: { width: N.env('width'), height: N.env('height'), availWidth: N.env('width'), availHeight: N.env('height'), colorDepth: 24, pixelDepth: 24 },
    innerWidth: N.env('width'), innerHeight: N.env('height'), outerWidth: N.env('width'), outerHeight: N.env('height'),
    devicePixelRatio: N.env('scale'), scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0, name: N.env('name'), closed: false, frameElement: null, opener: null,
    performance: { now() { return N.now(); }, timeOrigin: Date.now() },
    setTimeout(fn, ms, ...args) { return typeof fn !== 'function' && cspOn && !cspAsk('eval', '') ? 0 : addTimer(fn, ms, args, false); },
    setInterval(fn, ms, ...args) { return typeof fn !== 'function' && cspOn && !cspAsk('eval', '') ? 0 : addTimer(fn, ms, args, true); },
    clearTimeout: clearTimer, clearInterval: clearTimer,
    requestAnimationFrame(fn) { return addTimer(() => fn(N.now()), 16, [], false); },
    cancelAnimationFrame: clearTimer,
    queueMicrotask(fn) { Promise.resolve().then(fn); },
    getComputedStyle: computedStyle,
    scrollTo(x, y) { const to = typeof x === 'object' && x !== null ? x.top : y; if (to !== undefined) windowTo(to); },
    scrollBy(x, y) { windowTo(g.scrollY + (+(typeof x === 'object' && x !== null ? x.top : y) || 0)); },
    scroll(x, y) { g.scrollTo(x, y); }, focus() { if (focusDoc !== document) moveFocus(null, document); }, blur() {}, close() {}, stop() { stopLoading(document); },
    addEventListener: EventTarget.prototype.addEventListener, removeEventListener: EventTarget.prototype.removeEventListener,
    dispatchEvent: EventTarget.prototype.dispatchEvent,
    Node, Element, HTMLElement, HTMLUnknownElement, Document, HTMLDocument, XMLDocument, ProcessingInstruction, DocumentFragment, ShadowRoot, DocumentType, CharacterData, Text, CDATASection, Comment, Attr, HTMLAllCollection,
    NodeList, HTMLCollection, NamedNodeMap, DOMTokenList, DOMException, DOMImplementation, NodeFilter, NodeIterator, TreeWalker,
    Event, CustomEvent, UIEvent, MouseEvent, KeyboardEvent, EventTarget, XMLHttpRequest, Range, DOMRect, DOMRectReadOnly, ValidityState, FileList,
    StyleSheet, CSSStyleSheet, CSSRule, CSSRuleList, StyleSheetList,
    history, localStorage, sessionStorage, crypto, customElements, fetch, atob, btoa, matchMedia,
    getSelection() { return document.getSelection(); },
    postMessage(data, origin) {
      const copy = structuredClone(data);
      if (typeof origin === 'object' && origin !== null) origin = origin.targetOrigin;
      const source = (frameDocs.size && N.who()) || g;
      if (forHome(origin)) addTimer(() => dispatch(g, new MessageEvent('message', { data: copy, origin: HOME, source })), 0, [], false);
    },
    requestIdleCallback(fn, opts) { const start = N.now(); return addTimer(() => fn({ didTimeout: false, timeRemaining() { return Math.max(0, 50 - (N.now() - start)); } }), 1, [], false); },
    cancelIdleCallback: clearTimer,
    MutationObserver, URL, URLSearchParams, Blob, File, FileReader, FormData, ElementInternals, CustomStateSet, Headers, Request, Response, AbortController, AbortSignal,
    TextEncoder, TextDecoder, Storage, DOMParser, XMLSerializer, MediaQueryList, MessageEvent, MessageChannel, MessagePort, ErrorEvent, SecurityPolicyViolationEvent,
    PopStateEvent, HashChangeEvent, ProgressEvent, PointerEvent, XMLHttpRequestUpload, XMLHttpRequestEventTarget,
    CustomElementRegistry: function CustomElementRegistry() { throw new TypeError('Illegal constructor'); }, Crypto: function Crypto() { throw new TypeError('Illegal constructor'); },
    History: function History() { throw new TypeError('Illegal constructor'); },
    Audio: audioFor(document),
    Image: function Image(w, h) { const i = document.createElement('img'); if (w !== undefined) i.width = w; if (h !== undefined) i.height = h; return i; },
    Option: function Option(text, value, defaultSelected, selected) { const o = document.createElement('option'); if (text !== undefined) o.textContent = text; if (value !== undefined) o.value = value; if (defaultSelected) o.setAttribute('selected', ''); if (defaultSelected || selected) o.selected = !!selected; return o; },
  };
  win.Image.prototype = ifaces.HTMLImageElement.prototype;
  win.Audio.prototype = ifaces.HTMLAudioElement.prototype;
  win.Option.prototype = ifaces.HTMLOptionElement.prototype;
  for (const k in win) def(g, k, win[k]);
  Object.defineProperty(g, 'location', { get() { return location; }, set(u) { goTo(String(u)); }, configurable: true });
  for (const k in svgClasses) def(g, k, svgClasses[k]);
  g.Window = function Window() { throw new TypeError('Illegal constructor'); };
  // ---------------------------------------------------------------- more of the platform
  // Event types that only add fields to their base.
  const eventClass = (name, Base, fields) => {
    const C = { [name]: class extends Base {
      constructor(type, init) { super(type, init); init = init || {}; for (const k in fields) this[k] = k in init ? init[k] : fields[k]; }
    } }[name];
    def(g, name, C);
    return C;
  };
  eventClass('InputEvent', UIEvent, { data: null, inputType: '', isComposing: false, dataTransfer: null });
  class CompositionEvent extends UIEvent {
    constructor(type, init) { super(type, init); def(this, '_data', init && init.data !== undefined ? String(init.data) : ''); }
    get data() { return this._data; }
    initCompositionEvent(type, bubbles = false, cancelable = false, view = null, data = '') { this.initUIEvent(type, bubbles, cancelable, view, 0); def(this, '_data', String(data)); }
  }
  def(g, 'CompositionEvent', CompositionEvent);
  eventClass('FocusEvent', UIEvent, { relatedTarget: null });
  eventClass('WheelEvent', MouseEvent, { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0 });
  eventClass('AnimationEvent', Event, { animationName: '', elapsedTime: 0, pseudoElement: '' });
  eventClass('TransitionEvent', Event, { propertyName: '', elapsedTime: 0, pseudoElement: '' });
  eventClass('ClipboardEvent', Event, { clipboardData: null });
  eventClass('DragEvent', MouseEvent, { dataTransfer: null });
  eventClass('StorageEvent', Event, { key: null, oldValue: null, newValue: null, url: '', storageArea: null });
  eventClass('BeforeUnloadEvent', Event, {});
  eventClass('PageTransitionEvent', Event, { persisted: false });
  eventClass('PromiseRejectionEvent', Event, { promise: null, reason: undefined });
  eventClass('CloseEvent', Event, { wasClean: false, code: 0, reason: '' });
  eventClass('SubmitEvent', Event, { submitter: null });
  eventClass('FormDataEvent', Event, { formData: null });
  eventClass('MediaQueryListEvent', Event, { media: '', matches: false });
  // Reflected attributes and small element methods.
  const reflectBool = (name, attr) => Object.defineProperty(HTMLElement.prototype, name, { get() { return this.hasAttribute(attr); }, set(v) { if (v) this.setAttribute(attr, ''); else this.removeAttribute(attr); }, configurable: true });
  const reflectText = (proto, name, attr, fallback) => Object.defineProperty(proto, name, { get() { const v = this.getAttribute(attr); return v === null ? fallback : v; }, set(v) { if (v === null || v === undefined) this.removeAttribute(attr); else this.setAttribute(attr, String(v)); }, configurable: true });
  for (const [name, attr] of [['inert', 'inert'], ['autofocus', 'autofocus']]) if (!(name in HTMLElement.prototype)) reflectBool(name, attr);
  for (const [name, attr, fallback] of [['nonce', 'nonce', ''], ['enterKeyHint', 'enterkeyhint', ''], ['inputMode', 'inputmode', ''], ['slot', 'slot', '']]) {
    if (!(name in HTMLElement.prototype)) reflectText(HTMLElement.prototype, name, attr, fallback);
  }
  for (const [name, attr] of [['role', 'role'], ['ariaLabel', 'aria-label'], ['ariaHidden', 'aria-hidden'], ['ariaExpanded', 'aria-expanded'], ['ariaChecked', 'aria-checked'], ['ariaSelected', 'aria-selected'], ['ariaDisabled', 'aria-disabled'], ['ariaCurrent', 'aria-current'], ['ariaPressed', 'aria-pressed'], ['ariaLive', 'aria-live']]) {
    if (!(name in Element.prototype)) reflectText(Element.prototype, name, attr, null);
  }
  const enumerated = (name, attr, dflt) => Object.defineProperty(HTMLElement.prototype, name, { get() { const v = this.getAttribute(attr); return v === null ? dflt : v !== 'false'; }, set(v) { this.setAttribute(attr, v ? 'true' : 'false'); }, configurable: true });
  if (!('draggable' in HTMLElement.prototype)) enumerated('draggable', 'draggable', false);
  Object.defineProperty(HTMLElement.prototype, 'spellcheck', {
    get() { for (let n = this; n && n.nodeType === 1; n = n.parentNode) { const v = n.getAttribute('spellcheck'); if (v !== null && /^(|true|false)$/i.test(v)) return lower(v) !== 'false'; } return true; },
    set(v) { this.setAttribute('spellcheck', v ? 'true' : 'false'); }, configurable: true,
  });
  const EDITABLE = /^(true|false|plaintext-only|inherit)$/;
  Object.defineProperty(HTMLElement.prototype, 'contentEditable', {
    get() { const v = this.getAttribute('contenteditable'), k = v === '' ? 'true' : lower(v || ''); return EDITABLE.test(k) ? k : 'inherit'; },
    set(v) {
      const k = lower(String(v));
      if (!EDITABLE.test(k)) throw new DOMException(`Failed to set the 'contentEditable' property on 'HTMLElement': The value provided ('${v}') is not one of 'true', 'false', 'plaintext-only', or 'inherit'.`, 'SyntaxError');
      if (k === 'inherit') this.removeAttribute('contenteditable'); else this.setAttribute('contenteditable', k);
    }, configurable: true,
  });
  if (!('isContentEditable' in HTMLElement.prototype)) {
    Object.defineProperty(HTMLElement.prototype, 'isContentEditable', { get() { return N.edMode(this[ID]) !== 0; }, configurable: true });
  }
  if (!('checkVisibility' in Element.prototype)) {
    def(Element.prototype, 'checkVisibility', function (o) {
      if (!this.isConnected) return false;
      for (let n = this; n && n.nodeType === 1; n = n.parentNode) if (computedStyle(n).display === 'none') return false;
      if (o && (o.checkVisibilityCSS || o.visibilityProperty) && computedStyle(this).visibility !== 'visible') return false;
      if (o && (o.checkOpacity || o.opacityProperty)) for (let n = this; n && n.nodeType === 1; n = n.parentNode) if (+computedStyle(n).opacity === 0) return false;
      return true;
    });
  }
  for (const k of ['scrollTo', 'scroll']) if (!(k in Element.prototype)) def(Element.prototype, k, function (x, y) { const o = typeof x === 'object' && x !== null ? x : { left: x, top: y }; if (o.top !== undefined) this.scrollTop = +o.top || 0; if (o.left !== undefined) this.scrollLeft = +o.left || 0; });
  if (!('scrollBy' in Element.prototype)) def(Element.prototype, 'scrollBy', function (x, y) { const o = typeof x === 'object' && x !== null ? x : { left: x, top: y }; this.scrollTop += +o.top || 0; this.scrollLeft += +o.left || 0; });
  for (const k of ['setPointerCapture', 'releasePointerCapture']) if (!(k in Element.prototype)) def(Element.prototype, k, function () {});
  if (!('hasPointerCapture' in Element.prototype)) def(Element.prototype, 'hasPointerCapture', function () { return false; });
  // Web Animations: the style engine moves things, this keeps the time.
  const running = new Set(), dash = (k) => k === 'cssFloat' ? 'float' : k === 'cssOffset' ? 'offset' : k.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase());
  const DIRECTIONS = ['normal', 'reverse', 'alternate', 'alternate-reverse'], FILLS = ['none', 'forwards', 'backwards', 'both'];
  let animations = 0;
  function normalFrames(k) {
    const meta = (p) => p === 'offset' || p === 'easing' || p === 'composite';
    let out = [];
    if (k === null || k === undefined) return out;
    if (typeof k !== 'object') throw new TypeError('Keyframes must be an object or an array');
    if (typeof k[Symbol.iterator] === 'function') {
      for (const f of k) out.push(Object.assign({ offset: null, easing: 'linear', composite: 'auto' }, f));
      for (const f of out) if (f.offset !== null) { f.offset = +f.offset; if (!(f.offset >= 0 && f.offset <= 1)) throw new TypeError('Offsets must be between 0 and 1'); }
    } else {
      const at = new Map(), list = (v) => Array.isArray(v) ? v : [v];
      for (const p of Object.keys(k)) if (!meta(p)) {
        const l = list(k[p]);
        l.forEach((v, i) => { const o = l.length === 1 ? 1 : i / (l.length - 1); if (!at.has(o)) at.set(o, { offset: o, easing: 'linear', composite: 'auto' }); at.get(o)[p] = v; });
      }
      out = [...at.values()].sort((a, b) => a.offset - b.offset);
      if (k.offset !== undefined) list(k.offset).forEach((o, i) => { if (out[i]) out[i].offset = o; });
      if (k.easing !== undefined) { const e = list(k.easing); out.forEach((f, i) => { f.easing = e[i % e.length]; }); }
    }
    const n = out.length;
    for (const f of out) f.computedOffset = f.offset;
    if (n) {
      if (out[n - 1].computedOffset === null) out[n - 1].computedOffset = 1;
      if (n > 1 && out[0].computedOffset === null) out[0].computedOffset = 0;
      for (let i = 1; i < n; i++) if (out[i].computedOffset === null) {
        let j = i; while (out[j].computedOffset === null) j++;
        const a = out[i - 1].computedOffset, b = out[j].computedOffset;
        for (let m = i; m < j; m++) out[m].computedOffset = a + (b - a) * (m - i + 1) / (j - i + 1);
      }
    }
    return out;
  }
  const frameCss = (frames) => frames.map((f) => {
    let s = (f.computedOffset * 100).toFixed(4) + '%{animation-timing-function:' + f.easing + ';';
    for (const p of Object.keys(f)) if (p !== 'offset' && p !== 'easing' && p !== 'composite' && p !== 'computedOffset') s += dash(p) + ':' + f[p] + ';';
    return s + '}';
  }).join('');
  class AnimationEffect {
    constructor() { this._t = { delay: 0, direction: 'normal', duration: 'auto', easing: 'linear', endDelay: 0, fill: 'auto', iterationStart: 0, iterations: 1 }; def(this, '_a', null); }
    getTiming() { return Object.assign({}, this._t); }
    updateTiming(o) {
      const t = Object.assign({}, this._t);
      for (const k in o || {}) if (k in t && o[k] !== undefined) t[k] = o[k];
      if (t.duration !== 'auto' && !(+t.duration >= 0)) throw new TypeError('Invalid duration');
      if (!(+t.iterations >= 0)) throw new TypeError('Invalid iterations');
      if (!DIRECTIONS.includes(t.direction)) throw new TypeError('Invalid direction');
      if (t.fill !== 'auto' && !FILLS.includes(t.fill)) throw new TypeError('Invalid fill');
      this._t = t;
      if (this._a) this._a._sync();
    }
    get _active() { const d = this._t.duration === 'auto' ? 0 : +this._t.duration; return d === 0 ? 0 : d * this._t.iterations; }
    get _end() { return Math.max(0, +this._t.delay + this._active + +this._t.endDelay); }
    getComputedTiming() {
      const t = this.getTiming(), a = this._a, now = a ? a.currentTime : null;
      if (t.duration === 'auto') t.duration = 0;
      if (t.fill === 'auto') t.fill = 'none';
      t.activeDuration = this._active; t.endTime = this._end; t.localTime = now; t.progress = null; t.currentIteration = null;
      if (now !== null) {
        const x = now - t.delay, f = FILLS.indexOf(t.fill), over = x >= t.activeDuration;
        if ((x >= 0 || f & 2) && (!over || f & 1)) {
          const all = over ? t.iterations : x < 0 || !t.duration ? 0 : x / t.duration;
          const whole = over && all > 0 && all % 1 === 0;
          t.currentIteration = whole ? all - 1 : Math.floor(all);
          const p = whole ? 1 : all % 1, d = DIRECTIONS.indexOf(t.direction);
          t.progress = d === 1 || (d > 1 && (t.currentIteration % 2 === 1) === (d === 2)) ? 1 - p : p;
        }
      }
      return t;
    }
  }
  class KeyframeEffect extends AnimationEffect {
    constructor(target, frames, o) {
      super();
      if (target instanceof KeyframeEffect) { o = target._t; frames = target._f; target = target.target; }
      def(this, 'target', target); def(this, '_f', normalFrames(frames)); this.composite = 'replace'; this.iterationComposite = 'replace'; this.pseudoElement = (o && o.pseudoElement) || null;
      this.updateTiming(typeof o === 'number' ? { duration: o } : o);
    }
    getKeyframes() { return this._f.map((f) => Object.assign({}, f)); }
    setKeyframes(f) { def(this, '_f', normalFrames(f)); if (this._a) this._a._sync(); }
  }
  class Animation extends EventTarget {
    constructor(effect, timeline) {
      super();
      def(this, '_id', ++animations); def(this, '_s', { hold: null, start: null, rate: 1, timer: 0, done: false });
      this.id = ''; this.onfinish = this.oncancel = this.onremove = null; this.timeline = timeline === undefined ? document.timeline : timeline; this.replaceState = 'active';
      def(this, '_e', effect || null); if (effect) effect._a = this;
      this._promise();
      this.ready = Promise.resolve(this);
    }
    _promise() { let ok, no; this.finished = new Promise((a, b) => { ok = a; no = b; }); this.finished.catch(() => {}); def(this, '_ok', ok); def(this, '_no', no); this._s.done = false; }
    get effect() { return this._e; }
    set effect(e) { if (this._e) this._e._a = null; def(this, '_e', e); if (e) e._a = this; this._sync(); }
    get pending() { return false; }
    get startTime() { return this._s.start; }
    set startTime(v) { const t = this.currentTime; if (v === null) { this._s.hold = t; this._s.start = null; } else { this._s.start = +v; this._s.hold = null; } this._sync(); }
    get currentTime() {
      const s = this._s;
      if (s.hold !== null) return s.hold;
      if (s.start === null) return null;
      const t = (N.now() - s.start) * s.rate, end = this._e ? this._e._end : 0;
      return s.rate > 0 ? Math.min(t, end) : Math.max(t, 0);
    }
    set currentTime(v) {
      const s = this._s;
      if (v === null) return;
      if (s.start === null) s.hold = +v; else { s.hold = null; s.start = N.now() - v / s.rate; }
      this._sync();
    }
    get playbackRate() { return this._s.rate; }
    set playbackRate(r) { const t = this.currentTime; this._s.rate = +r; if (t !== null) this.currentTime = t; }
    updatePlaybackRate(r) { this.playbackRate = r; }
    get playState() {
      const t = this.currentTime, s = this._s;
      if (t === null) return 'idle';
      if (s.start === null) return 'paused';
      return s.rate > 0 ? (t >= (this._e ? this._e._end : 0) ? 'finished' : 'running') : s.rate < 0 && t <= 0 ? 'finished' : 'running';
    }
    play() {
      const s = this._s, end = this._e ? this._e._end : 0;
      let t = this.currentTime;
      if (t === null || (s.rate > 0 && t >= end)) t = s.rate < 0 ? end : 0; else if (s.rate < 0 && t <= 0) t = end;
      if (s.done) this._promise();
      s.hold = null; s.start = N.now() - t / (s.rate || 1);
      this._sync();
    }
    pause() { const t = this.currentTime; this._s.hold = t === null ? 0 : t; this._s.start = null; this._sync(); }
    reverse() { this.playbackRate = -this._s.rate; this.play(); }
    finish() {
      const s = this._s, end = this._e ? this._e._end : 0;
      if (!s.rate || (s.rate > 0 && end === Infinity)) fail('InvalidStateError');
      s.hold = null; s.start = N.now() - (s.rate > 0 ? end / s.rate : 0);
      this._sync();
    }
    cancel() {
      const s = this._s, was = this.playState;
      s.hold = s.start = null;
      this._sync();
      if (was === 'idle') return;
      this._no(new DOMException('The animation was cancelled', 'AbortError')); this._promise();
      this._tell('cancel');
    }
    persist() { this.replaceState = 'persisted'; }
    commitStyles() { const e = this._e; if (!e || !e.target) return; const st = computedStyle(e.target); for (const f of e._f) for (const p of Object.keys(f)) { const k = dash(p), v = st.getPropertyValue(k); if (v) e.target.style.setProperty(k, v); } }
    _tell(kind) {
      const e = new Event(kind); e.currentTime = kind === 'finish' ? this.currentTime : null; e.timelineTime = N.now();
      addTimer(() => { const h = this['on' + kind]; if (typeof h === 'function') h.call(this, e); this.dispatchEvent(e); }, 0, [], false);
    }
    _sync() {
      const s = this._s, e = this._e, state = this.playState;
      if (s.timer) { clearTimer(s.timer); s.timer = 0; }
      if (state === 'idle' || !e) running.delete(this); else running.add(this);
      const over = state === 'finished', fill = e ? Math.max(0, FILLS.indexOf(e._t.fill)) : 0;
      if (over && !(fill & 1)) running.delete(this);
      if (e && e.target) {
        if (state === 'idle' || (over && !(fill & (s.rate < 0 ? 2 : 1)))) N.animate(e.target[ID], this._id, null, '', []);
        else {
          const t = e._t, rate = Math.abs(s.rate) || 1, end = e._end, back = s.rate < 0;
          let direction = DIRECTIONS.indexOf(t.direction), now = this.currentTime;
          // Played backwards it is the same animation from the other end.
          if (back) { now = end - now; if (t.iterations % 2 === 1 || direction < 2) direction ^= 1; }
          N.animate(e.target[ID], this._id, frameCss(e._f), t.easing, [(t.duration === 'auto' ? 0 : +t.duration) / rate, (back ? +t.endDelay : +t.delay) / rate, t.iterations, direction, back ? (fill >> 1) | ((fill & 1) << 1) : fill, now / rate, state !== 'running' ? 1 : 0]);
        }
      }
      if (over && !s.done) { s.done = true; this._ok(this); this._tell('finish'); }
      if (state === 'running' && s.rate) {
        const left = (s.rate > 0 ? e ? e._end - this.currentTime : 0 : this.currentTime) / Math.abs(s.rate);
        if (left < 2 ** 31) s.timer = addTimer(() => { s.timer = 0; this._sync(); }, Math.max(0, left), [], false);
      }
    }
  }
  const timeline = { get currentTime() { return N.now(); } };
  Object.defineProperty(Document.prototype, 'timeline', { configurable: true, get() { return timeline; } });
  for (const c of [AnimationEffect, KeyframeEffect, Animation]) def(g, c.name, c);
  def(Element.prototype, 'animate', function (frames, o) {
    const a = new Animation(new KeyframeEffect(this, frames, o));
    if (o && typeof o === 'object' && o.id !== undefined) a.id = String(o.id);
    a.play();
    return a;
  });
  const under = (el, deep) => [...running].filter((a) => a._e && a._e.target && (a._e.target === el || (deep && el.contains(a._e.target))));
  def(Element.prototype, 'getAnimations', function (o) { return under(this, o && o.subtree); });
  // Document odds and ends.
  const docProps = {
    scrollingElement: { get() { return this.documentElement; } },
    fullscreenElement: { get() { return null; } }, fullscreenEnabled: { get() { return false; } }, pictureInPictureEnabled: { get() { return false; } },
    lastModified: { get() { const d = new Date(this._changed === undefined ? Date.now() : this._changed), p = (n) => (n < 10 ? '0' : '') + n; return p(d.getMonth() + 1) + '/' + p(d.getDate()) + '/' + d.getFullYear() + ' ' + p(d.getHours()) + ':' + p(d.getMinutes()) + ':' + p(d.getSeconds()); } },
    designMode: { get() { return this._design ? 'on' : 'off'; }, set(v) { const k = lower(String(v)); if (k !== 'on' && k !== 'off') return; def(this, '_design', k === 'on'); N.edDesign(this[ID], k === 'on'); } },
    dir: { get() { const e = this.documentElement; return e ? e.getAttribute('dir') || '' : ''; }, set(v) { const e = this.documentElement; if (e) e.setAttribute('dir', v); } },
    prerendering: { get() { return false; } }, wasDiscarded: { get() { return false; } },
  };
  for (const k in docProps) if (!(k in Document.prototype)) Object.defineProperty(Document.prototype, k, Object.assign({ configurable: true }, docProps[k]));
  if (!('getAnimations' in Document.prototype)) def(Document.prototype, 'getAnimations', function () { return under(this, true); });
  if (!('exitFullscreen' in Document.prototype)) def(Document.prototype, 'exitFullscreen', function () { return Promise.resolve(); });
  if (!('elementsFromPoint' in Document.prototype)) {
    def(Document.prototype, 'elementsFromPoint', function (x, y) { const top = this.documentElement; return top ? boxesAt([top], x, y) : []; });
    def(Document.prototype, 'elementFromPoint', function (x, y) {
      const top = this.documentElement;
      x = +x; y = +y;
      const size = inFrame(top || this) ? N.docSize(this[ID]) : [g.innerWidth, g.innerHeight];
      if (!top || !(x >= 0 && y >= 0) || ((this === document || inFrame(top)) && (x >= size[0] || y >= size[1]))) return null;
      const by = this === document || inFrame(top) ? goneY(top) : 0;
      let n = wrap(N.hit(top[ID], x, y + by, by));
      // What is in a shadow tree is not told: its host is.
      for (let r = n && n.getRootNode(); r && r !== this && r.host; r = n.getRootNode()) n = r.host;
      return n || top;
    });
  }
  // Fonts: what the page's @font-face rules and scripts have loaded, and what is still on its way.
  const STAGES = ['unloaded', 'loading', 'loaded', 'error'];
  const faceData = new WeakMap();
  // Each descriptor as scripts call it, what it is if it is not said, and what a rule calls it.
  const TOLD = [['weight', 'normal', 'font-weight'], ['style', 'normal', 'font-style'], ['stretch', 'normal', 'font-stretch'], ['display', 'auto', 'font-display'], ['unicodeRange', 'U+0-10FFFF', 'unicode-range'],
    ['featureSettings', 'normal', 'font-feature-settings'], ['variationSettings', 'normal', 'font-variation-settings'], ['sizeAdjust', '100%', 'size-adjust'],
    ['ascentOverride', 'normal', 'ascent-override'], ['descentOverride', 'normal', 'descent-override'], ['lineGapOverride', 'normal', 'line-gap-override']];
  const readFace = (line) => { const p = line.split('\t'), d = { family: p[0], stage: +p[p.length - 1] }; TOLD.forEach((t, i) => { d[t[0]] = p[i + 1]; }); return d; };
  const cssText = (d) => `font-family: ${JSON.stringify(d.family)}; src: ${d.source}` + TOLD.filter((t) => d[t[0]] !== t[1]).map((t) => `; ${t[2]}: ${d[t[0]]}`).join('');
  const reach = (f, stage) => {
    const own = faceData.get(f);
    if (own.stage >= stage && !own.rule) return;
    if (stage > 1 && own.stage < 2) stage === 2 ? own.yes(f) : own.no(new DOMException('A network error occurred.', 'NetworkError'));
    own.stage = stage;
  };
  const later = (fn) => g.setTimeout(fn, 25);
  class FontFace {
    constructor(family, source, descriptors) {
      if (arguments.length < 2) throw new TypeError("Failed to construct 'FontFace': 2 arguments required");
      const d = { family: String(family), variant: 'normal' };
      let bad = '';
      for (const [k, usual, name] of TOLD) {
        const given = descriptors && descriptors[k];
        const v = given === undefined ? usual : N.fonts(7, name, String(given));
        d[k] = v === null ? usual : v;
        if (v === null) bad = `Failed to set '${given}' as a property value.`;
      }
      d.stage = 0;
      d.promise = new Promise((yes, no) => { d.yes = yes; d.no = no; });
      d.promise.catch(() => {});
      faceData.set(this, d);
      if (bad) { d.stage = 3; d.no(new DOMException(bad, 'SyntaxError')); return; }
      if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) {
        const whole = source instanceof ArrayBuffer;
        const name = N.fontData(whole ? source : source.buffer, whole ? 0 : source.byteOffset, source.byteLength);
        d.source = name ? `url("${name}")` : '';
        if (name) d.stage = 2, d.yes(this);
        else d.stage = 3, d.no(new DOMException('Invalid font data in ArrayBuffer.', 'SyntaxError'));
        return;
      }
      d.source = String(source);
      if (N.fonts(1, cssText(d), '') == null) d.stage = 3, d.no(new DOMException(`The source provided ('${d.source}') could not be parsed as a value list.`, 'SyntaxError'));
    }
    get status() { return STAGES[faceData.get(this).stage]; }
    get loaded() { return faceData.get(this).promise; }
    load() {
      const d = faceData.get(this);
      if (d.rule) return document.fonts[FETCH](this);
      if (d.stage) return d.promise;
      const see = () => {
        d.stage = +(N.fonts(2, cssText(d), '') || 3);
        if (d.stage === 1) later(see);
        else if (d.stage === 2) d.yes(this);
        else d.stage = 3, d.no(new DOMException('A network error occurred.', 'NetworkError'));
      };
      d.stage = 1;
      Promise.resolve().then(see);
      return d.promise;
    }
  }
  const FETCH = Symbol('fetch');
  // A family is told as a style sheet would have it.
  const GENERIC = /^(serif|sans-serif|monospace|cursive|fantasy|system-ui|math|emoji|fangsong|ui-(serif|sans-serif|monospace|rounded))$/i;
  Object.defineProperty(FontFace.prototype, 'family', { get() {
    const d = faceData.get(this);
    return d.rule || (/^-?[a-z_\u0080-\uffff][\w\u0080-\uffff-]*$/i.test(d.family) && !GENERIC.test(d.family)) ? d.family : JSON.stringify(d.family);
  }, set(v) { change(this, 'family', String(v)); }, enumerable: true, configurable: true });
  Object.defineProperty(FontFace.prototype, 'variant', { get() { return 'normal'; }, set() {}, enumerable: true, configurable: true });
  for (const [k, , name] of TOLD) Object.defineProperty(FontFace.prototype, k, { get() { return faceData.get(this)[k]; }, set(v) {
    const said = N.fonts(7, name, String(v));
    if (said === null) throw new DOMException(`Failed to set the '${k}' property on 'FontFace': Failed to set '${v}' as a property value.`, 'SyntaxError');
    change(this, k, said);
  }, enumerable: true, configurable: true });
  /** Give a face another descriptor, on the page too if it is one of its faces. Those of style sheets stay as these say. */
  const change = (f, k, v) => {
    const d = faceData.get(f);
    if (d.rule || d[k] === v) return;
    const was = cssText(d);
    d[k] = v;
    if (d.listed) N.fonts(8, was, cssText(d));
  };
  class FontFaceSet extends EventTarget {
    #added = new Set();
    #rules = new Map();
    #waiting = null;
    /** The page's faces: those of its style sheets, then those of scripts. */
    #all() {
      const lines = (N.fonts(0, '', '') || '').split('\n').filter(Boolean).map(readFace);
      const listed = [...this.#added].filter((f) => faceData.get(f).listed), seen = new Map(), n = lines.length - listed.length;
      const out = lines.slice(0, Math.max(n, 0)).map((d) => {
        let key = [d.family, ...TOLD.map((t) => d[t[0]])].join('\t');
        while (seen.has(key)) key += '\t';
        let f = this.#rules.get(key);
        if (!f) {
          f = new FontFace(d.family, 'local(x)');
          Object.assign(faceData.get(f), d, { rule: true, stage: 0 });
        }
        reach(f, d.stage);
        seen.set(key, f);
        return f;
      });
      this.#rules = seen;
      // Text loads those of scripts as well.
      listed.forEach((f, i) => lines[n + i] && reach(f, lines[n + i].stage));
      // Those without a source to read are nowhere but here.
      return [...out, ...listed, ...[...this.#added].filter((f) => !listed.includes(f))];
    }
    get status() { return this.#all().some((f) => f.status === 'loading') ? 'loading' : 'loaded'; }
    /** Kept once the page has loaded, been laid out and has no font on its way. */
    get ready() {
      return this.#waiting || (this.#waiting = new Promise((yes) => {
        const see = () => {
          if (document.readyState !== 'complete') return g.addEventListener('load', see, { once: true });
          if (this.status === 'loading') { this.#told(); return later(see); }
          yes(this);
        };
        see();
      }));
    }
    /** Say that fonts are loading, and when they have. */
    #telling = false;
    #told() {
      if (this.#telling) return;
      const faces = this.#all().filter((f) => f.status === 'loading');
      if (!faces.length) return;
      this.#telling = true;
      const say = (type, fontfaces) => this.dispatchEvent(new FontFaceSetLoadEvent(type, { fontfaces }));
      later(() => say('loading', faces));
      const see = () => {
        this.#all();
        if (faces.some((f) => f.status === 'loading')) return later(see);
        this.#telling = false;
        say('loadingdone', faces.filter((f) => f.status === 'loaded'));
        const lost = faces.filter((f) => f.status === 'error');
        if (lost.length) say('loadingerror', lost);
      };
      later(see);
    }
    add(f) {
      if (!faceData.has(f)) throw new TypeError("parameter 1 is not of type 'FontFace'");
      // One of a style sheet is there already.
      if (faceData.get(f).rule) return this;
      if (!this.#added.has(f)) { this.#added.add(f); faceData.get(f).listed = N.fonts(3, cssText(faceData.get(f)), '') != null; }
      return this;
    }
    delete(f) {
      if (!this.#added.delete(f)) return false;
      if (faceData.get(f).listed) N.fonts(4, cssText(faceData.get(f)), '');
      return true;
    }
    clear() { for (const f of [...this.#added]) this.delete(f); }
    has(f) { return this.#all().includes(f); }
    get size() { return this.#all().length; }
    forEach(fn, self) { for (const f of this.#all()) fn.call(self, f, f, this); }
    values() { return this.#all().values(); }
    keys() { return this.values(); }
    *entries() { for (const f of this.#all()) yield [f, f]; }
    [Symbol.iterator]() { return this.values(); }
    #for(font, text) {
      const all = this.#all(), got = N.fonts(5, String(font), text === undefined ? ' ' : String(text));
      if (got == null) throw new DOMException(`Could not resolve '${font}' as a font.`, 'SyntaxError');
      return got.split(' ').filter(Boolean).map((i) => all[i]).filter(Boolean);
    }
    check(font, text) { return this.#for(font, text).every((f) => f.status === 'loaded'); }
    load(font, text) {
      let faces;
      try { faces = this.#for(font, text); } catch (e) { return Promise.reject(e); }
      return Promise.all(faces.map((f) => f.load()));
    }
    /** Load a face of a style sheet before any text needs it. */
    [FETCH](f) {
      const at = this.#all().indexOf(f);
      if (at >= 0 && f.status === 'unloaded') N.fonts(6, String(at), '');
      const see = () => { this.#all(); if (f.status === 'loading' || f.status === 'unloaded') later(see); };
      see();
      return f.loaded;
    }
  }
  handlerProp(FontFaceSet, ['loading', 'loadingdone', 'loadingerror']);
  class FontFaceSetLoadEvent extends Event {
    constructor(type, init) { super(type, init); Object.defineProperty(this, 'fontfaces', { value: Object.freeze([...(init && init.fontfaces || [])]), enumerable: true }); }
  }
  def(g, 'FontFaceSetLoadEvent', FontFaceSetLoadEvent);
  def(g, 'FontFace', FontFace);
  def(g, 'FontFaceSet', FontFaceSet);
  if (!('fonts' in Document.prototype)) { const set = new FontFaceSet(); Object.defineProperty(Document.prototype, 'fonts', { get() { return set; }, configurable: true }); }
  // ---- performance timeline
  const perf = g.performance;
  const perfEntries = [];
  const perfObservers = new Set();
  class PerformanceEntry {
    constructor(name, entryType, startTime, duration) { this.name = name; this.entryType = entryType; this.startTime = startTime; this.duration = duration; }
    toJSON() { return Object.assign({}, this); }
  }
  const entryList = (list) => ({ getEntries: () => list.slice(), getEntriesByType: (t) => list.filter((e) => e.entryType === t), getEntriesByName: (n, t) => list.filter((e) => e.name === n && (t === undefined || e.entryType === t)) });
  const flushPerf = (o) => {
    if (o._due) return;
    o._due = true;
    Promise.resolve().then(() => { o._due = false; const list = o._queue.splice(0); if (list.length) try { o._fn(entryList(list), o); } catch (err) { report(err); } });
  };
  const addEntry = (e) => {
    perfEntries.push(e);
    if (perfEntries.length > 5000) perfEntries.splice(0, 1000);
    for (const o of perfObservers) if (o._types.has(e.entryType)) { o._queue.push(e); flushPerf(o); }
  };
  const markTime = (v) => {
    if (v === undefined) return undefined;
    if (typeof v === 'number') return v;
    for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === 'mark' && perfEntries[i].name === String(v)) return perfEntries[i].startTime;
    if (perf.timing && typeof perf.timing[v] === 'number') return perf.timing[v] - perf.timeOrigin;
    throw new DOMException("The mark '" + v + "' does not exist.", 'SyntaxError');
  };
  const navEntry = new PerformanceEntry(String(location.href), 'navigation', 0, 0);
  Object.assign(navEntry, { type: 'navigate', initiatorType: 'navigation', redirectCount: 0, nextHopProtocol: '', fetchStart: 0, responseStart: 0, responseEnd: 0, domInteractive: 0, domContentLoadedEventStart: 0, domContentLoadedEventEnd: 0, domComplete: 0, loadEventStart: 0, loadEventEnd: 0, transferSize: 0, encodedBodySize: 0, decodedBodySize: 0 });
  perfEntries.push(navEntry);
  const origin = perf.timeOrigin;
  const timing = { navigationStart: origin, fetchStart: origin, domainLookupStart: origin, domainLookupEnd: origin, connectStart: origin, connectEnd: origin, secureConnectionStart: 0, requestStart: origin, responseStart: origin, responseEnd: origin, redirectStart: 0, redirectEnd: 0, unloadEventStart: 0, unloadEventEnd: 0, domLoading: origin, domInteractive: 0, domContentLoadedEventStart: 0, domContentLoadedEventEnd: 0, domComplete: 0, loadEventStart: 0, loadEventEnd: 0 };
  document.addEventListener('DOMContentLoaded', () => { const t = perf.now(); navEntry.domInteractive = navEntry.domContentLoadedEventStart = navEntry.domContentLoadedEventEnd = t; timing.domInteractive = timing.domContentLoadedEventStart = timing.domContentLoadedEventEnd = Math.round(origin + t); });
  g.addEventListener('load', () => { const t = perf.now(); navEntry.domComplete = navEntry.loadEventStart = navEntry.loadEventEnd = navEntry.duration = t; timing.domComplete = timing.loadEventStart = timing.loadEventEnd = Math.round(origin + t); });
  Object.assign(perf, {
    timing, navigation: { type: 0, redirectCount: 0, TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2, TYPE_RESERVED: 255 },
    mark(name, o) {
      if (arguments.length === 0) throw new TypeError('mark needs a name');
      const e = new PerformanceEntry(String(name), 'mark', o && o.startTime !== undefined ? +o.startTime : perf.now(), 0);
      e.detail = o && o.detail !== undefined ? o.detail : null;
      addEntry(e);
      return e;
    },
    measure(name, a, b) {
      let start, end, detail = null;
      if (a !== null && typeof a === 'object') { start = markTime(a.start); end = markTime(a.end); detail = a.detail === undefined ? null : a.detail; if (a.duration !== undefined) { if (start === undefined) start = (end === undefined ? perf.now() : end) - a.duration; else if (end === undefined) end = start + +a.duration; } }
      else { start = markTime(a === null ? undefined : a); end = markTime(b); }
      if (start === undefined) start = 0;
      if (end === undefined) end = perf.now();
      const e = new PerformanceEntry(String(name), 'measure', start, end - start);
      e.detail = detail;
      addEntry(e);
      return e;
    },
    getEntries() { return perfEntries.slice(); },
    getEntriesByType(t) { return perfEntries.filter((e) => e.entryType === t); },
    getEntriesByName(n, t) { return perfEntries.filter((e) => e.name === n && (t === undefined || e.entryType === t)); },
    clearMarks(n) { for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === 'mark' && (n === undefined || perfEntries[i].name === n)) perfEntries.splice(i, 1); },
    clearMeasures(n) { for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === 'measure' && (n === undefined || perfEntries[i].name === n)) perfEntries.splice(i, 1); },
    clearResourceTimings() {}, setResourceTimingBufferSize() {},
    toJSON() { return { timeOrigin: perf.timeOrigin, timing: Object.assign({}, timing), navigation: { type: 0, redirectCount: 0 } }; },
  });
  class PerformanceObserver {
    constructor(fn) { if (typeof fn !== 'function') throw new TypeError('PerformanceObserver needs a callback'); this._fn = fn; this._types = new Set(); this._queue = []; this._due = false; }
    observe(o) {
      o = o || {};
      const types = o.entryTypes ? Array.from(o.entryTypes) : o.type !== undefined ? [o.type] : null;
      if (!types) throw new TypeError('observe() needs a type or entryTypes');
      for (const t of types) this._types.add(String(t));
      perfObservers.add(this);
      if (o.buffered) for (const e of perfEntries) if (this._types.has(e.entryType)) this._queue.push(e);
      if (this._queue.length) flushPerf(this);
    }
    disconnect() { perfObservers.delete(this); this._types.clear(); this._queue.length = 0; }
    takeRecords() { return this._queue.splice(0); }
  }
  PerformanceObserver.supportedEntryTypes = ['mark', 'measure', 'navigation'];
  def(g, 'PerformanceObserver', PerformanceObserver);
  def(g, 'PerformanceEntry', PerformanceEntry);
  // ---- observers of geometry. Boxes are measured when something is first observed, after
  // the page loads, and whenever the window scrolls or changes size.
  const sizeObservers = new Set(), viewObservers = new Set();
  let geometryDue = false;
  const checkGeometry = () => {
    geometryDue = false;
    for (const o of Array.from(sizeObservers)) o._check();
    for (const o of Array.from(viewObservers)) o._check();
  };
  const geometryChanged = () => { if (!geometryDue && (sizeObservers.size || viewObservers.size)) { geometryDue = true; addTimer(checkGeometry, 0, [], false); } };
  class ResizeObserver {
    constructor(fn) { if (typeof fn !== 'function') throw new TypeError('ResizeObserver needs a callback'); this._fn = fn; this._seen = new Map(); }
    observe(el) { if (!isNode(el)) throw new TypeError('not an Element'); if (!this._seen.has(el)) this._seen.set(el, null); sizeObservers.add(this); geometryChanged(); }
    unobserve(el) { this._seen.delete(el); if (!this._seen.size) sizeObservers.delete(this); }
    disconnect() { this._seen.clear(); sizeObservers.delete(this); }
    _check() {
      const entries = [];
      for (const [el, old] of this._seen) {
        const r = el.getBoundingClientRect();
        const cs = computedStyle(el);
        const px = (v) => parseFloat(v) || 0;
        const w = Math.max(0, r.width - px(cs.paddingLeft) - px(cs.paddingRight) - px(cs.borderLeftWidth) - px(cs.borderRightWidth));
        const h = Math.max(0, r.height - px(cs.paddingTop) - px(cs.paddingBottom) - px(cs.borderTopWidth) - px(cs.borderBottomWidth));
        if (old && old[0] === w && old[1] === h) continue;
        this._seen.set(el, [w, h]);
        const box = (iw, ih) => [{ inlineSize: iw, blockSize: ih }];
        entries.push({ target: el, contentRect: new DOMRect(px(cs.paddingLeft), px(cs.paddingTop), w, h), contentBoxSize: box(w, h), borderBoxSize: box(r.width, r.height), devicePixelContentBoxSize: box(w, h) });
      }
      if (entries.length) try { this._fn(entries, this); } catch (err) { report(err); }
    }
  }
  def(g, 'ResizeObserver', ResizeObserver);
  class IntersectionObserver {
    constructor(fn, o) {
      if (typeof fn !== 'function') throw new TypeError('IntersectionObserver needs a callback');
      o = o || {};
      this._fn = fn; this._seen = new Map(); this._queue = [];
      this.root = o.root || null;
      this.rootMargin = o.rootMargin === undefined ? '0px 0px 0px 0px' : String(o.rootMargin);
      const t = o.threshold === undefined ? [0] : [].concat(o.threshold).map(Number).sort((a, b) => a - b);
      this.thresholds = t.length ? t : [0];
      const m = this.rootMargin.trim().split(/\s+/);
      this._margin = [m[0], m[1] === undefined ? m[0] : m[1], m[2] === undefined ? m[0] : m[2], m[3] === undefined ? (m[1] === undefined ? m[0] : m[1]) : m[3]];
    }
    observe(el) { if (!isNode(el)) throw new TypeError('not an Element'); if (!this._seen.has(el)) this._seen.set(el, null); viewObservers.add(this); geometryChanged(); }
    unobserve(el) { this._seen.delete(el); if (!this._seen.size) viewObservers.delete(this); }
    disconnect() { this._seen.clear(); viewObservers.delete(this); }
    takeRecords() { return this._queue.splice(0); }
    _check() {
      const rr = this.root && this.root.nodeType === 1 ? this.root.getBoundingClientRect() : new DOMRect(0, 0, g.innerWidth, g.innerHeight);
      const len = (v, whole) => (/%$/.test(v) ? parseFloat(v) * whole / 100 : parseFloat(v)) || 0;
      const [mt, mr, mb, ml] = [len(this._margin[0], rr.height), len(this._margin[1], rr.width), len(this._margin[2], rr.height), len(this._margin[3], rr.width)];
      const whole = { left: rr.left - ml, top: rr.top - mt, right: rr.right + mr, bottom: rr.bottom + mb };
      const entries = [], own = this.root && this.root.nodeType === 1;
      for (const [el, old] of this._seen) {
        const r = el.getBoundingClientRect(), doc = own ? null : inFrame(el), root = doc ? seenOf(doc, whole) : whole;
        const cut = N.seen(el[ID], own ? this.root[ID] : null), sx = goneX(el), sy = goneY(el);
        const shown = el.isConnected && !(r.width === 0 && r.height === 0 && r.left === 0 && r.top === 0);
        let left = Math.max(r.left, root.left), top = Math.max(r.top, root.top), right = Math.min(r.right, root.right), bottom = Math.min(r.bottom, root.bottom);
        if (cut) { left = Math.max(left, cut[0] - sx); top = Math.max(top, cut[1] - sy); right = Math.min(right, cut[2] - sx); bottom = Math.min(bottom, cut[3] - sy); }
        const hit = shown && right >= left && bottom >= top;
        const area = r.width * r.height;
        const ratio = !hit ? 0 : area > 0 ? Math.min(1, ((right - left) * (bottom - top)) / area) : 1;
        let step = -1;
        if (hit) for (let i = 0; i < this.thresholds.length; i++) if (ratio >= this.thresholds[i]) step = i;
        if (old !== null && old === step) continue;
        this._seen.set(el, step);
        entries.push({ target: el, time: N.now(), isIntersecting: step >= 0, intersectionRatio: ratio, boundingClientRect: r, rootBounds: new DOMRect(whole.left, whole.top, whole.right - whole.left, whole.bottom - whole.top), intersectionRect: hit ? new DOMRect(left, top, right - left, bottom - top) : new DOMRect(0, 0, 0, 0), isVisible: false });
      }
      if (entries.length) try { this._fn(entries, this); } catch (err) { report(err); }
    }
  }
  def(g, 'IntersectionObserver', IntersectionObserver);
  const input0 = g.__input;
  g.__input = function (kind) { const r = input0.apply(this, arguments); if (kind === 'scroll' || kind === 'resize') geometryChanged(); return r; };
  g.addEventListener('load', geometryChanged);
  partMoved = geometryChanged;
  // ---- the window
  // PDFs are shown by a viewer built in, and the lists say so in the one form pages look for (HTML, 8.9.1.6).
  const pdfPlugins = [], pdfTypes = [];
  {
    const named = (list, key) => { for (const item of list) Object.defineProperty(list, item[key], { value: item, configurable: true }); list.item = (i) => list[i >>> 0] || null; list.namedItem = (n) => list.find((item) => item[key] === String(n)) || null; };
    for (const name of ['PDF Viewer', 'Chrome PDF Viewer', 'Chromium PDF Viewer', 'Microsoft Edge PDF Viewer', 'WebKit built-in PDF']) pdfPlugins.push(Object.assign([], { name, description: 'Portable Document Format', filename: 'internal-pdf-viewer' }));
    for (const type of ['application/pdf', 'text/pdf']) pdfTypes.push({ type, description: 'Portable Document Format', suffixes: 'pdf', enabledPlugin: pdfPlugins[0] });
    for (const p of pdfPlugins) { p.push(...pdfTypes); named(p, 'type'); }
    named(pdfPlugins, 'name'); named(pdfTypes, 'type');
    pdfPlugins.refresh = () => {};
  }
  Object.assign(g.navigator, {
    hardwareConcurrency: 4, maxTouchPoints: 0, webdriver: false, doNotTrack: null, pdfViewerEnabled: true, plugins: pdfPlugins, mimeTypes: pdfTypes,
    sendBeacon(url, data) { try { fetch(String(url), { method: 'POST', body: data === undefined ? null : data, keepalive: true }).catch(() => {}); return true; } catch (e) { return false; } },
    vibrate() { return false; },
  });
  if (opaque) for (const k of ['localStorage', 'sessionStorage']) Object.defineProperty(g, k, { get() { notHere(k); }, configurable: true, enumerable: true });
  Object.defineProperty(g, 'origin', { get() { return HOME; }, configurable: true });
  def(g, 'isSecureContext', /^(https:|file:)$/.test(location.protocol) || (farAbove !== null && /^(about|data|blob):$/.test(location.protocol) && N.env('safe')) || /^((.*\.)?localhost|127(\.\d+){3}|\[::1\])$/.test(location.hostname));
  // User-Agent Client Hints, 4: what the user agent says, in parts. What would help to tell people apart is left empty.
  if (g.isSecureContext) {
    class NavigatorUAData {
      constructor(key) { if (key !== N) throw new TypeError('Illegal constructor'); }
      get brands() { return BRANDS; }
      get mobile() { return false; }
      get platform() { return N.env('system'); }
      toJSON() { return { brands: BRANDS, mobile: false, platform: this.platform }; }
      getHighEntropyValues(hints) {
        return new Promise((resolve) => {
          const full = BRANDS.map((b) => ({ brand: b.brand, version: b.version + '.0.0.0' }));
          const more = { architecture: '', bitness: '', formFactors: ['Desktop'], fullVersionList: full, model: '', platformVersion: '', uaFullVersion: full[0].version, wow64: false };
          const out = this.toJSON();
          for (const h of Array.from(hints, String)) if (Object.prototype.hasOwnProperty.call(more, h)) out[h] = more[h];
          resolve(out);
        });
      }
    }
    const BRANDS = Object.freeze(JSON.parse(N.env('brands')).map(([brand, version]) => Object.freeze({ brand, version })));
    def(g, 'NavigatorUAData', NavigatorUAData);
    Object.defineProperty(g.navigator, 'userAgentData', { value: new NavigatorUAData(N), enumerable: true, configurable: true });
  }
  for (const [k, f] of Object.entries(dialogsOf(document))) def(g, k, f);
  def(g, 'print', () => {});
  def(g, 'open', () => null);
  def(g, 'reportError', (e) => report(e));
  const vv = new EventTarget();
  Object.defineProperties(vv, { width: { get: () => g.innerWidth }, height: { get: () => g.innerHeight }, scale: { value: 1 }, offsetLeft: { value: 0 }, offsetTop: { value: 0 }, pageLeft: { get: () => g.scrollX }, pageTop: { get: () => g.scrollY } });
  def(g, 'visualViewport', vv);
  def(g, 'CSS', {
    supports(a, b) { return N.cssSupports(b === undefined ? String(a) : '(' + a + ':' + b + ')'); },
    escape(v) {
      const s = String(v);
      let out = '';
      for (let i = 0; i < s.length; i++) {
        const c = s.charCodeAt(i), ch = s[i];
        if (c === 0) out += '\uFFFD';
        else if ((c >= 1 && c <= 31) || c === 127 || (i === 0 && c >= 48 && c <= 57) || (i === 1 && c >= 48 && c <= 57 && s[0] === '-')) out += '\\' + c.toString(16) + ' ';
        else if (i === 0 && s.length === 1 && ch === '-') out += '\\-';
        else if (c >= 128 || ch === '-' || ch === '_' || /[0-9A-Za-z]/.test(ch)) out += ch;
        else out += '\\' + ch;
      }
      return out;
    },
  });
  const channels = new Map();
  class BroadcastChannel extends EventTarget {
    constructor(name) { super(); this.name = String(name); this._open = true; this.onmessage = null; if (!channels.has(this.name)) channels.set(this.name, new Set()); channels.get(this.name).add(this); }
    postMessage(data) {
      if (!this._open) throw new DOMException('The channel is closed', 'InvalidStateError');
      const copy = structuredClone(data);
      for (const other of channels.get(this.name) || []) {
        if (other === this) continue;
        addTimer(() => { if (!other._open) return; const ev = new MessageEvent('message', { data: copy, origin: HOME }); if (typeof other.onmessage === 'function') try { other.onmessage(ev); } catch (e) { report(e); } dispatch(other, ev); }, 0, [], false);
      }
    }
    close() { this._open = false; const set = channels.get(this.name); if (set) set.delete(this); }
  }
  def(g, 'BroadcastChannel', BroadcastChannel);
  def(g, 'scheduler', {
    postTask(fn, o) { return new Promise((resolve, reject) => { addTimer(() => { try { resolve(fn()); } catch (e) { reject(e); } }, (o && o.delay) || 0, [], false); }); },
    yield() { return new Promise((resolve) => addTimer(resolve, 0, [], false)); },
  });
  for (const [name, obj] of [['Navigator', g.navigator], ['Screen', g.screen], ['Performance', perf], ['Location', location]]) {
    if (typeof g[name] !== 'undefined') continue;
    const C = function () { throw new TypeError('Illegal constructor'); };
    Object.defineProperty(C, 'name', { value: name });
    Object.defineProperty(C, Symbol.hasInstance, { value: (v) => v === obj });
    def(g, name, C);
  }
  // ---------------------------------------------------------------- Intl
  // English formatting in the local time zone: enough for pages that format dates, numbers and lists.
  if (typeof g.Intl === 'undefined') {
    const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
    const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
    const pad = (n) => (n < 10 ? '0' : '') + n;
    const localeOf = (l) => { const v = Array.isArray(l) ? l[0] : l; return typeof v === 'string' && v ? v : 'en-US'; };
    const zoneName = () => {
      const off = -new Date().getTimezoneOffset();
      if (off === 0) return 'UTC';
      // Etc/GMT zones count the other way round.
      return off % 60 === 0 ? 'Etc/GMT' + (off > 0 ? '-' : '+') + Math.abs(off / 60) : 'UTC';
    };
    class DateTimeFormat {
      constructor(locales, options) { this._l = localeOf(locales); this._o = Object.assign({}, options); }
      resolvedOptions() { return Object.assign({ locale: this._l, calendar: 'gregory', numberingSystem: 'latn', timeZone: this._o.timeZone || zoneName() }, this._o); }
      formatToParts(date) {
        const o = this._o;
        let d = date === undefined ? new Date() : new Date(date);
        if (isNaN(d)) throw new RangeError('Invalid time value');
        const utc = o.timeZone === 'UTC' || o.timeZone === 'GMT';
        const get = (k) => d[(utc ? 'getUTC' : 'get') + k]();
        const none = !o.weekday && !o.year && !o.month && !o.day && !o.hour && !o.minute && !o.second && !o.dateStyle && !o.timeStyle;
        const ds = o.dateStyle, ts = o.timeStyle;
        const want = {
          weekday: o.weekday || (ds === 'full' ? 'long' : undefined),
          year: o.year || (ds || none ? 'numeric' : undefined),
          month: o.month || (ds === 'full' || ds === 'long' ? 'long' : ds === 'medium' ? 'short' : ds || none ? 'numeric' : undefined),
          day: o.day || (ds || none ? 'numeric' : undefined),
          hour: o.hour || (ts ? 'numeric' : undefined),
          minute: o.minute || (ts ? '2-digit' : undefined),
          second: o.second || (ts && ts !== 'short' ? '2-digit' : undefined),
        };
        const parts = [];
        const lit = (v) => { if (parts.length) parts.push({ type: 'literal', value: v }); };
        if (want.weekday) parts.push({ type: 'weekday', value: want.weekday === 'long' ? DAYS[get('Day')] : DAYS[get('Day')].slice(0, 3) });
        const textual = want.month === 'long' || want.month === 'short' || want.month === 'narrow';
        const month = !want.month ? null : want.month === 'long' ? MONTHS[get('Month')] : want.month === 'short' ? MONTHS[get('Month')].slice(0, 3) : want.month === 'narrow' ? MONTHS[get('Month')][0] : want.month === '2-digit' ? pad(get('Month') + 1) : String(get('Month') + 1);
        const day = want.day ? (want.day === '2-digit' ? pad(get('Date')) : String(get('Date'))) : null;
        const year = want.year ? (want.year === '2-digit' ? pad(get('FullYear') % 100) : String(get('FullYear'))) : null;
        if (textual) {
          if (month) { lit(', '); parts.push({ type: 'month', value: month }); }
          if (day) { lit(' '); parts.push({ type: 'day', value: day }); }
          if (year) { lit(', '); parts.push({ type: 'year', value: year }); }
        } else {
          if (month) { lit(', '); parts.push({ type: 'month', value: month }); }
          if (day) { lit('/'); parts.push({ type: 'day', value: day }); }
          if (year) { lit('/'); parts.push({ type: 'year', value: year }); }
        }
        if (want.hour) {
          const h24 = o.hour12 === false || o.hourCycle === 'h23' || o.hourCycle === 'h24';
          const h = get('Hours');
          const shown = h24 ? h : (h % 12 || 12);
          lit(', ');
          parts.push({ type: 'hour', value: want.hour === '2-digit' || (h24 && want.minute) ? pad(shown) : String(shown) });
          if (want.minute) { parts.push({ type: 'literal', value: ':' }); parts.push({ type: 'minute', value: pad(get('Minutes')) }); }
          if (want.second) { parts.push({ type: 'literal', value: ':' }); parts.push({ type: 'second', value: pad(get('Seconds')) }); }
          if (!h24) { parts.push({ type: 'literal', value: ' ' }); parts.push({ type: 'dayPeriod', value: h < 12 ? 'AM' : 'PM' }); }
        } else if (want.minute || want.second) {
          if (want.minute) { lit(', '); parts.push({ type: 'minute', value: pad(get('Minutes')) }); }
          if (want.second) { lit(':'); parts.push({ type: 'second', value: pad(get('Seconds')) }); }
        }
        if (o.timeZoneName) { parts.push({ type: 'literal', value: ' ' }); parts.push({ type: 'timeZoneName', value: utc ? 'UTC' : 'GMT' + (get('TimezoneOffset') ? (d.getTimezoneOffset() > 0 ? '-' : '+') + Math.abs(d.getTimezoneOffset() / 60) : '') }); }
        return parts;
      }
      format(date) { return this.formatToParts(date).map((p) => p.value).join(''); }
      formatRange(a, b) { return this.format(a) + ' \u2013 ' + this.format(b); }
      static supportedLocalesOf(l) { return l === undefined ? [] : [].concat(l); }
    }
    Object.defineProperty(DateTimeFormat.prototype, 'format', { get() { const f = (d) => this.formatToParts(d).map((p) => p.value).join(''); return f; }, configurable: true });
    const SYMBOLS = { USD: '$', EUR: '\u20AC', GBP: '\u00A3', JPY: '\u00A5', AUD: 'A$', CAD: 'CA$', NZD: 'NZ$', INR: '\u20B9', CNY: 'CN\u00A5' };
    class NumberFormat {
      constructor(locales, options) { this._l = localeOf(locales); this._o = Object.assign({}, options); }
      resolvedOptions() { return Object.assign({ locale: this._l, numberingSystem: 'latn', style: 'decimal', useGrouping: true }, this._o); }
      _num(v) {
        const o = this._o;
        let n = Number(v);
        if (isNaN(n)) return 'NaN';
        if (!isFinite(n)) return (n < 0 ? '-' : '') + '\u221E';
        if (o.style === 'percent') n *= 100;
        let suffix = '';
        if (o.notation === 'compact') {
          const a = Math.abs(n);
          const [div, s] = a >= 1e12 ? [1e12, 'T'] : a >= 1e9 ? [1e9, 'B'] : a >= 1e6 ? [1e6, 'M'] : a >= 1e3 ? [1e3, 'K'] : [1, ''];
          n /= div; suffix = s;
        }
        const currency = o.style === 'currency';
        const minF = o.minimumFractionDigits !== undefined ? +o.minimumFractionDigits : currency ? 2 : 0;
        const maxF = Math.max(minF, o.maximumFractionDigits !== undefined ? +o.maximumFractionDigits : currency ? 2 : o.style === 'percent' ? 0 : suffix ? (Math.abs(n) < 100 ? 1 : 0) : 3);
        let text = Math.abs(n).toFixed(Math.min(maxF, 20));
        if (text.indexOf('.') >= 0) {
          let [int, frac] = text.split('.');
          while (frac.length > minF && frac.endsWith('0')) frac = frac.slice(0, -1);
          text = frac ? int + '.' + frac : int;
        }
        let [int, frac] = text.split('.');
        if (o.minimumIntegerDigits) while (int.length < o.minimumIntegerDigits) int = '0' + int;
        if (o.useGrouping !== false) int = int.replace(/\B(?=(\d{3})+(?!\d))/g, ',');
        return [n < 0 || Object.is(n, -0) && false ? '-' : '', int, frac, suffix];
      }
      formatToParts(v) {
        const r = this._num(v);
        if (typeof r === 'string') return [{ type: 'nan', value: r }];
        const [sign, int, frac, suffix] = r, o = this._o, parts = [];
        if (sign) parts.push({ type: 'minusSign', value: '-' });
        if (o.style === 'currency') parts.push({ type: 'currency', value: o.currencyDisplay === 'code' ? (o.currency || '') + '\u00A0' : SYMBOLS[o.currency] || (o.currency || '') + '\u00A0' });
        parts.push({ type: 'integer', value: int });
        if (frac) { parts.push({ type: 'decimal', value: '.' }); parts.push({ type: 'fraction', value: frac }); }
        if (suffix) parts.push({ type: 'compact', value: suffix });
        if (o.style === 'percent') parts.push({ type: 'percentSign', value: '%' });
        if (o.style === 'unit' && o.unit) parts.push({ type: 'unit', value: ' ' + o.unit });
        return parts;
      }
      static supportedLocalesOf(l) { return l === undefined ? [] : [].concat(l); }
    }
    Object.defineProperty(NumberFormat.prototype, 'format', { get() { return (v) => this.formatToParts(v).map((p) => p.value).join(''); }, configurable: true });
    class PluralRules {
      constructor(locales, options) { this._l = localeOf(locales); this._o = Object.assign({}, options); }
      select(n) {
        n = Number(n);
        if (this._o.type === 'ordinal') { const a = n % 10, b = n % 100; return a === 1 && b !== 11 ? 'one' : a === 2 && b !== 12 ? 'two' : a === 3 && b !== 13 ? 'few' : 'other'; }
        return n === 1 ? 'one' : 'other';
      }
      resolvedOptions() { return { locale: this._l, type: this._o.type || 'cardinal' }; }
      static supportedLocalesOf(l) { return l === undefined ? [] : [].concat(l); }
    }
    class Collator {
      constructor(locales, options) { this._l = localeOf(locales); this._o = Object.assign({}, options); }
      resolvedOptions() { return Object.assign({ locale: this._l, usage: 'sort', sensitivity: 'variant' }, this._o); }
      static supportedLocalesOf(l) { return l === undefined ? [] : [].concat(l); }
    }
    Object.defineProperty(Collator.prototype, 'compare', { get() {
      const o = this._o;
      if (!o.numeric && (o.sensitivity === undefined || o.sensitivity === 'variant')) return (a, b) => String(a).localeCompare(String(b));
      return (a, b) => String(a).localeCompare(String(b), undefined, o);
    }, configurable: true });
    class RelativeTimeFormat {
      constructor(locales, options) { this._l = localeOf(locales); this._o = Object.assign({}, options); }
      format(v, unit) {
        unit = String(unit).replace(/s$/, '');
        const n = Math.abs(v);
        if (this._o.numeric === 'auto' && n === 0) return unit === 'day' ? 'today' : unit === 'second' ? 'now' : 'this ' + unit;
        if (this._o.numeric === 'auto' && n === 1 && unit === 'day') return v < 0 ? 'yesterday' : 'tomorrow';
        const text = new NumberFormat().format(n) + ' ' + unit + (n === 1 ? '' : 's');
        return v < 0 || Object.is(v, -0) ? text + ' ago' : 'in ' + text;
      }
      formatToParts(v, unit) { return [{ type: 'literal', value: this.format(v, unit) }]; }
      resolvedOptions() { return { locale: this._l, style: this._o.style || 'long', numeric: this._o.numeric || 'always', numberingSystem: 'latn' }; }
      static supportedLocalesOf(l) { return l === undefined ? [] : [].concat(l); }
    }
    class ListFormat {
      constructor(locales, options) { this._l = localeOf(locales); this._o = Object.assign({}, options); }
      format(list) {
        const a = Array.from(list, String), word = this._o.type === 'disjunction' ? 'or' : 'and';
        if (this._o.type === 'unit') return a.join(', ');
        return a.length < 2 ? a.join('') : a.length === 2 ? a[0] + ' ' + word + ' ' + a[1] : a.slice(0, -1).join(', ') + ', ' + word + ' ' + a[a.length - 1];
      }
      formatToParts(list) { return [{ type: 'literal', value: this.format(list) }]; }
      static supportedLocalesOf(l) { return l === undefined ? [] : [].concat(l); }
    }
    class Locale {
      constructor(tag, options) {
        const parts = String(tag).split('-');
        this.language = (options && options.language) || parts[0].toLowerCase();
        this.script = parts.find((p, i) => i > 0 && p.length === 4);
        this.region = (options && options.region) || (parts.find((p, i) => i > 0 && (p.length === 2 || /^\d{3}$/.test(p))) || '').toUpperCase() || undefined;
        this.baseName = [this.language, this.script, this.region].filter(Boolean).join('-');
      }
      toString() { return this.baseName; }
      maximize() { return this; }
      minimize() { return this; }
    }
    class DisplayNames {
      constructor(locales, options) { this._o = Object.assign({}, options); }
      of(code) { return String(code); }
      static supportedLocalesOf(l) { return l === undefined ? [] : [].concat(l); }
    }
    class Segmenter {
      constructor(locales, options) { this._o = Object.assign({}, options); }
      segment(text) {
        text = String(text);
        const kind = this._o.granularity || 'grapheme';
        const pieces = kind === 'word' ? text.match(/[\p{L}\p{N}_']+|[^\p{L}\p{N}_']/gu) || [] : kind === 'sentence' ? text.match(/[^.!?]+[.!?]*\s*/g) || [] : Array.from(text);
        let index = 0;
        const out = pieces.map((segment) => { const s = { segment, index, input: text }; if (kind === 'word') s.isWordLike = /[\p{L}\p{N}]/u.test(segment); index += segment.length; return s; });
        out.containing = (i) => out.find((s) => i >= s.index && i < s.index + s.segment.length);
        return out;
      }
      static supportedLocalesOf(l) { return l === undefined ? [] : [].concat(l); }
    }
    def(g, 'Intl', {
      DateTimeFormat, NumberFormat, PluralRules, Collator, RelativeTimeFormat, ListFormat, Locale, DisplayNames, Segmenter,
      getCanonicalLocales(l) { return l === undefined ? [] : [].concat(l).map(String); },
      supportedValuesOf() { return []; },
    });
    // The constructors may be called without `new`.
    for (const name of ['DateTimeFormat', 'NumberFormat', 'Collator']) {
      const C = g.Intl[name];
      const f = function (l, o) { return new C(l, o); };
      f.prototype = C.prototype;
      f.supportedLocalesOf = C.supportedLocalesOf;
      Object.defineProperty(f, 'name', { value: name });
      g.Intl[name] = f;
    }
  }
  // The window has a place for the handler of every event that reaches it, so strict code can fill it.
  for (const k of ('abort animationcancel animationend animationiteration animationstart auxclick beforeinput beforematch beforetoggle blur cancel canplay canplaythrough change click close contextmenu copy cuechange cut dblclick drag dragend dragenter ' +
    'dragleave dragover dragstart drop durationchange emptied ended error focus formdata gotpointercapture input invalid keydown keypress keyup load loadeddata loadedmetadata loadstart lostpointercapture mousedown mouseenter mouseleave mousemove ' +
    'mouseout mouseover mouseup paste pause play playing pointercancel pointerdown pointerenter pointerleave pointermove pointerout pointerover pointerup progress ratechange reset resize scroll scrollend securitypolicyviolation seeked seeking ' +
    'select selectionchange selectstart slotchange stalled submit suspend timeupdate toggle transitioncancel transitionend transitionrun transitionstart volumechange waiting wheel ' +
    'afterprint beforeprint beforeunload hashchange languagechange message messageerror offline online pagehide pageshow popstate rejectionhandled storage unhandledrejection unload').split(' ')) if (!('on' + k in g)) g['on' + k] = null;
  // What `Object.prototype.toString` calls them.
  for (const k of Object.getOwnPropertyNames(g)) {
    if (!/^[A-Z]/.test(k) || native.has(k)) continue;
    const c = g[k], p = typeof c === 'function' && c.prototype;
    if (p && !Object.hasOwn(p, Symbol.toStringTag)) Object.defineProperty(p, Symbol.toStringTag, { value: k, configurable: true });
  }
  // What the window of a frame starts with: everything here that the language does not bring itself.
  // `Temporal` is left alone, as it is made when first looked at.
  for (const k of Object.getOwnPropertyNames(g)) if (!k.startsWith('__') && k !== 'Temporal') platform.push([k, Object.getOwnPropertyDescriptor(g, k)]);
  // Elements can be named as if they were variables: by id, or some by name. That is looked at last.
  // How many frames there are in a document; a script may have something of its own by that name.
  function countFrames(view, doc) {
    Object.defineProperty(view, 'length', { get() { return doc === document || frameDocs.has(doc[ID]) ? N.framesIn(doc[ID]).length / 2 : 0; }, set(value) { Object.defineProperty(view, 'length', { value, writable: true, enumerable: true, configurable: true }); }, enumerable: true, configurable: true });
  }
  function nameWindow(view, doc) {
    // Most names asked for are of nothing at all (`typeof feature`, the handler of an event passing by):
    // the native side keeps what it found, and did not find, until the document changes.
    const find = (k) => {
      if (typeof k !== 'string' || k === '' || k.startsWith('__')) return undefined;
      const c = k.charCodeAt(0);
      if (c > 47 && c < 58 && /^(0|[1-9]\d{0,8})$/.test(k)) { const id = doc === document || frameDocs.has(doc[ID]) ? N.framesIn(doc[ID])[k * 2] : undefined; return id === undefined ? undefined : wrap(id).contentWindow; }
      const r = N.byId(doc[ID], k, true);
      if (r === null) return undefined;
      const el = wrap(r);
      return el.localName === 'iframe' && el.getAttribute('name') === k ? el.contentWindow : el;
    };
    const base = Object.getPrototypeOf(view);
    Object.setPrototypeOf(view, new Proxy(Object.create(base), {
      has(t, k) { return k in t || find(k) !== undefined; },
      get(t, k, r) { return k in t ? Reflect.get(t, k, r) : find(k); },
    }));
  }
  countFrames(g, document);
  nameWindow(g, document);
  // ---------------------------------------------------------------- stopping
  // The page's load was stopped: there is no `load` event any more; and if its markup was still
  // being read then, nothing can be written to it.
  let unloaded = false, aborted = false;
  // Was the document in a frame stopped while it was being read?
  const hushed = (doc) => (!!doc && doc._hushed === true) || N.env('halted');
  // HTML, "stop loading": what is under way for a document is broken off, in the order and with the
  // events that Chrome has for it. A WebSocket is not part of a load, and goes on.
  function stopLoading(doc) {
    const page = doc === document, id = page ? 0 : doc[ID], of = (d) => page || d === id;
    if (!page && !frameDocs.has(id)) return;
    const reading = doc.readyState === 'loading';
    if (page) {
      if (!booted) for (const n of N.query(0, 'img', false) || []) if (N.image(n)[0]) awaited.add(wrap(n));
      unloaded = true;
      if (reading) aborted = true;
      booted = true;
      for (const d of frameDocs.values()) if (d._waiting) def(d, '_hushed', true);
      // A frame that had not begun to load stays empty.
      for (const n of N.query(0, 'iframe, object, embed', false) || []) {
        const el = wrap(n);
        if (framed(el) && !el._ran && el._cdoc === undefined && !farEls.has(el)) { def(el, '_ran', true); def(el, '_goto', 'about:blank'); }
        if (el._farLoad) def(el, '_farLoad', null);
      }
      N.stop(reading && currentScript && currentScript.isConnected ? currentScript[ID] : null);
      N.loaded();
      ver++;
    } else if (doc._waiting || reading) def(doc, '_hushed', true);
    if (doc.readyState !== 'complete') {
      if (page) doc.readyState = 'complete'; else def(doc, 'readyState', 'complete');
      dispatch(doc, new Event('readystatechange'));
    }
    for (const [s, d] of [...sources]) if (of(d)) { s.close(); dispatch(s, new Event('error')); }
    const gone = [[], [], []];
    for (const [n, f] of [...requests]) if (of(f.doc)) { requests.delete(n); gone[f.what].push(() => f(null)); }
    gone[1] = [...sending].filter(([, d]) => of(d)).map(([x]) => () => x._broken());
    addTimer(() => {
      for (const f of gone.flat()) { try { f(); } catch (e) { report(e); } N.jobs(); }
      if (page) { checkImages(); return; }
      for (const el of [...awaited]) if (el.ownerDocument === doc && N.image(el[ID])[0] === 1) { awaited.delete(el); dispatch(el, new Event('error')); }
    }, 0, [], false);
  }
  // The user has stopped it. `read`: the markup was read to its end, and the page hears of that first.
  g.__stopped = function (read) {
    if (read && !booted) {
      documentRead();
      booted = true;
      for (const n of N.query(0, 'img', false) || []) if (N.image(n)[0]) awaited.add(wrap(n));
      dispatch(document, new Event('DOMContentLoaded', { bubbles: true }));
    }
    stopLoading(document);
  };
  // For the parts of the platform that have files of their own.
  g.__inner = shared = { forSelections: Object.assign(selections, { Range, cmpPoints, nodeLen, indexOf, ranges, activeField, toggled, toByteString, composition, composes, moveFocus: (el) => moveFocus(el), active: () => document._active || null, styleOf: (el) => computedStyle(el) }), ID, wrap, isNode, attrNode, mixin, Attr, Document, version: () => ver, N, def, cspAsk, askingFor, addTimer, dispatch, handlerProp, EventTarget, Event, MessageEvent, ErrorEvent, MessagePort, Blob, File, fail, barred, transfer, decodeText, Request, Response, Headers, fetched, sockets, platform,
    idOf(doc) { return doc[ID]; }, shade(el) { watching = true; const root = wrap(N.attachShadow(el[ID], false)); ver++; return root; }, listens(t, type) { const m = listeners.get(t), l = m && m.get(type); return !!l && l.length > 0; },
    expose(k, v) { if (typeof v === 'function' && v.prototype && !Object.hasOwn(v.prototype, Symbol.toStringTag)) Object.defineProperty(v.prototype, Symbol.toStringTag, { value: k, configurable: true }); def(g, k, v); platform.push([k, Object.getOwnPropertyDescriptor(g, k)]); },
    heard(f) { hear = f; }, after(f) { ended = f; }, reported(f) { passOn = f; },
    resolve(u) { const p = N.urlParse(u, document.baseURI); return p === null ? null : p[0]; } };
})(globalThis);
