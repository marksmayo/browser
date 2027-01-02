// What is selected in a document, as scripts see it, and the clipboard. The selection itself is
// kept on the native side, where the user's own goes too: here it is read before each use, and
// written back whenever a script, or a change to the document, moves it.
(function (g) {
  'use strict';
  const I = g.__inner, { N, ID, def, wrap, isNode, fail, dispatch, Event, EventTarget, Blob, addTimer, Document } = I;
  const { Range, cmpPoints, nodeLen, indexOf, ranges, activeField, toggled, toByteString } = I.forSelections;
  const { Promise, DOMException, TypeError, Object, String, Symbol, Map, Proxy, Reflect, Uint8Array, File, DOMParser, ClipboardEvent, InputEvent, getComputedStyle } = g;
  const { defineProperty } = Object;
  // What a class of the platform has can be counted, unlike what a class of a script has.
  const expose = (k, C) => {
    for (const o of [C, C.prototype]) for (const m of Object.getOwnPropertyNames(o)) {
      const d = Object.getOwnPropertyDescriptor(o, m);
      if (d.configurable && !/^(constructor|length|name|prototype)$/.test(m)) { d.enumerable = true; defineProperty(o, m, d); }
    }
    I.expose(k, C);
  };
  const KEY = {};
  const rootOf = (n) => n.getRootNode();
  // In the document, or in a shadow tree of it.
  const within = (n, doc) => { let r = rootOf(n); while (r.host) r = rootOf(r.host); return r === doc; };
  const soon = (f) => addTimer(f, 0, [], false);

  // ---------------------------------------------------------------- events
  // However often a selection changes at a time, its document or field hears of it once.
  const due = { selectionchange: new WeakSet(), select: new WeakSet() };
  function changed(target, type = 'selectionchange') {
    if (due[type].has(target)) return;
    due[type].add(target);
    soon(() => { due[type].delete(target); dispatch(target, trusted(new Event(type, { bubbles: target.nodeType === 1, composed: target.nodeType === 1 && type === 'selectionchange' }))); });
  }
  const trusted = (e) => { e.isTrusted = true; return e; };
  function fieldChanged(el, some) {
    changed(el);
    if (some) changed(el, 'select');
  }

  // ---------------------------------------------------------------- Selection
  const inner = new WeakMap(), of = new WeakMap(), fixed = new WeakMap();
  const at = (s) => { const i = inner.get(s); if (!i) throw new TypeError('Illegal invocation'); read(i); return i; };

  // What a script may know of a place: outside of shadow trees, in which it is where their host is.
  function outside(doc, id, offset) {
    let n = wrap(id);
    for (let root; (root = rootOf(n)) !== doc && root.host; n = n.parentNode) { n = root.host; offset = indexOf(n); if (!n.parentNode) break; }
    return rootOf(n) === doc ? [n, Math.min(offset, nodeLen(n))] : null;
  }
  // A range that was never given to anybody is used again; one that was goes on by itself.
  function drop(i) {
    const r = i.range;
    if (!r) return;
    def(r, '_own', null);
    if (!i.out) { const k = ranges.indexOf(r); if (k >= 0) ranges.splice(k, 1); }
    i.range = null; i.out = false;
  }
  function hold(i, r, out) { drop(i); i.range = r; i.out = out; def(r, '_own', i); }
  const points = (i) => { const r = i.range; return !r ? null : i.back ? [r.ec, r.eo, r.sc, r.so] : [r.sc, r.so, r.ec, r.eo]; };

  // The user may have selected something else since.
  function read(i) {
    const now = N.picked(i.doc[ID]), key = now ? now.join() : '';
    if (key === i.seen) return;
    i.seen = key;
    if (!now) { drop(i); return; }
    const a = outside(i.doc, now[0], now[1]), f = outside(i.doc, now[2], now[3]);
    if (!a || !f) { drop(i); return; }
    place(i, a[0], a[1], f[0], f[1]);
  }
  function place(i, an, ao, fn, fo) {
    // Of two trees only the last place counts.
    if (rootOf(an) !== rootOf(fn)) { an = fn; ao = fo; }
    i.back = cmpPoints(an, ao, fn, fo) > 0;
    const r = new Range(i.doc);
    if (i.back) { r.sc = fn; r.so = fo; r.ec = an; r.eo = ao; } else { r.sc = an; r.so = ao; r.ec = fn; r.eo = fo; }
    hold(i, r, false);
  }
  // Tell the native side where the range is now. Answers whether that is news.
  function write(i) {
    const p = points(i);
    // A range that was taken out of the document selects nothing in it.
    if (p && !within(p[0], i.doc)) { drop(i); return write(i); }
    const key = p ? [p[0][ID], p[1], p[2][ID], p[3]].join() : '';
    if (key === i.seen) return false;
    i.seen = key;
    if (p) N.pick(i.doc[ID], p[0][ID], p[1], p[2][ID], p[3]); else N.pick(i.doc[ID]);
    return true;
  }
  function select(i, an, ao, fn, fo) { place(i, an, ao, fn, fo); if (write(i)) { changed(i.doc); follow(i); } }
  // Where a script selects something that is edited, the focus goes.
  function follow(i) {
    const p = points(i), top = p && N.edHost(p[2][ID]);
    if (top === null || top === undefined || N.edHost(p[0][ID]) !== top) return;
    const el = wrap(top), { active, moveFocus } = I.forSelections, now = active();
    if (!el.hasAttribute('contenteditable')) moveFocus(null);
    else if (now !== el && !(now && el.contains(now) && !activeField(i.doc))) moveFocus(el);
  }
  function clear(i) { drop(i); if (write(i)) changed(i.doc); }
  // A document that changes moves what is selected in it, of which nobody is told; a script that moves the range is.
  I.forSelections.moved = (i, byScript) => { if (byScript) i.back = false; if (i.range && write(i) && byScript) { changed(i.doc); follow(i); } };

  const fits = (n, o, name) => {
    if (!isNode(n)) throw new TypeError("parameter 1 is not of type 'Node'");
    if (n.nodeType === 10) fail('InvalidNodeTypeError');
    if (o > nodeLen(n)) throw new DOMException(`Failed to execute '${name}' on 'Selection': The offset ${o} is larger than the node's length (${nodeLen(n)}).`, 'IndexSizeError');
  };
  const need = (n, name, args) => { if (args < n) throw new TypeError(`Failed to execute '${name}' on 'Selection': ${n} argument${n > 1 ? 's' : ''} required, but only ${args} present.`); };
  const none = () => fail('InvalidStateError');
  // The field that the selection stands at, if there is one: its text is what is selected.
  const field = (i) => { const el = activeField(i.doc), r = i.range; return el && r && r.collapsed && r.sc === el.parentNode && r.so === indexOf(el) ? el : null; };
  const fieldText = (el) => { const a = el.selectionStart, z = el.selectionEnd; return a === null || el.type === 'password' ? '' : el.value.slice(a, z); };

  // Whether the text at a place goes to the left: by the letters on both sides of it, or else by its block.
  const LEFTWARD = /[\u0590-\u08FF\uFB1D-\uFDFF\uFE70-\uFEFC]/;
  function leftward([, , n, o], letters) {
    if (letters && n.nodeType === 3) {
      const [a, z] = [n.data[o - 1], n.data[o]].map((c) => (c && /\p{L}/u.test(c) ? LEFTWARD.test(c) : null));
      if (a !== null || z !== null) { if (a === z || z === null) return a; if (a === null) return z; }
    }
    const own = n.nodeType === 1 ? n : n.parentElement;
    return !!own && getComputedStyle(own).direction === 'rtl';
  }

  class StaticRange {
    constructor(init) {
      if (!init || !isNode(init.startContainer) || !isNode(init.endContainer)) throw new TypeError("parameter 1 is not of type 'StaticRangeInit'.");
      for (const n of [init.startContainer, init.endContainer]) if (n.nodeType === 10 || n.nodeType === 2) fail('InvalidNodeTypeError');
      fixed.set(this, [init.startContainer, init.startOffset >>> 0, init.endContainer, init.endOffset >>> 0]);
    }
    get startContainer() { return fixed.get(this)[0]; }
    get startOffset() { return fixed.get(this)[1]; }
    get endContainer() { return fixed.get(this)[2]; }
    get endOffset() { return fixed.get(this)[3]; }
    get collapsed() { const [a, i, b, j] = fixed.get(this); return a === b && i === j; }
  }
  expose('StaticRange', StaticRange);

  class Selection {
    constructor() {
      const [key, doc] = arguments;
      if (key !== KEY) throw new TypeError('Illegal constructor');
      inner.set(this, { doc, range: null, out: false, back: false, seen: '' });
    }
    get anchorNode() { const p = points(at(this)); return p ? p[0] : null; }
    get anchorOffset() { const p = points(at(this)); return p ? p[1] : 0; }
    get focusNode() { const p = points(at(this)); return p ? p[2] : null; }
    get focusOffset() { const p = points(at(this)); return p ? p[3] : 0; }
    get isCollapsed() { const r = at(this).range; return !r || r.collapsed; }
    get rangeCount() { return at(this).range ? 1 : 0; }
    get type() { const i = at(this), r = i.range; if (!r) return 'None'; if (!r.collapsed) return 'Range'; const el = field(i); return el && fieldText(el) ? 'Range' : 'Caret'; }
    get direction() { const i = at(this), r = i.range; return !r || r.collapsed ? 'none' : i.back ? 'backward' : 'forward'; }
    get baseNode() { return this.anchorNode; }
    get baseOffset() { return this.anchorOffset; }
    get extentNode() { return this.focusNode; }
    get extentOffset() { return this.focusOffset; }
    addRange(range) {
      need(1, 'addRange', arguments.length);
      if (!(range instanceof Range)) throw new TypeError("parameter 1 is not of type 'Range'.");
      const i = at(this);
      if (i.range || rootOf(range.sc) !== i.doc) return;
      i.back = false;
      hold(i, range, true);
      if (write(i)) changed(i.doc);
    }
    collapse(node, offset = 0) {
      need(1, 'collapse', arguments.length);
      const i = at(this);
      if (node === null || node === undefined) { clear(i); return; }
      offset >>>= 0;
      fits(node, offset, 'collapse');
      if (within(node, i.doc)) select(i, node, offset, node, offset);
    }
    setPosition(node, offset = 0) { need(1, 'setPosition', arguments.length); this.collapse(node, offset); }
    collapseToEnd() { const i = at(this), r = i.range; if (!r) none(); select(i, r.ec, r.eo, r.ec, r.eo); }
    collapseToStart() { const i = at(this), r = i.range; if (!r) none(); select(i, r.sc, r.so, r.sc, r.so); }
    containsNode(node, partly = false) {
      need(1, 'containsNode', arguments.length);
      if (!isNode(node)) throw new TypeError("parameter 1 is not of type 'Node'.");
      const r = at(this).range;
      if (!r || rootOf(node) !== rootOf(r.sc)) return false;
      const p = node.parentNode;
      if (!p) return !!partly;
      // What a host has but gives no place in its shadow tree does not show.
      for (let n = node; n.parentNode; n = n.parentNode) if (n.parentNode.shadowRoot && !n.assignedSlot) return false;
      const k = indexOf(node);
      // A text is in it as soon as any of it is.
      if (partly || node.nodeType === 3) return cmpPoints(p, k, r.ec, r.eo) < 0 && cmpPoints(p, k + 1, r.sc, r.so) > 0;
      return cmpPoints(r.sc, r.so, p, k) <= 0 && cmpPoints(p, k + 1, r.ec, r.eo) <= 0;
    }
    deleteFromDocument() { const i = at(this); if (i.range && !field(i)) i.range.deleteContents(); }
    empty() { clear(at(this)); }
    removeAllRanges() { clear(at(this)); }
    extend(node, offset = 0) {
      need(1, 'extend', arguments.length);
      const i = at(this), p = points(i);
      if (!isNode(node)) throw new TypeError("parameter 1 is not of type 'Node'.");
      if (!within(node, i.doc)) return;
      if (!p) throw new DOMException("Failed to execute 'extend' on 'Selection': This Selection object doesn't have any Ranges.", 'InvalidStateError');
      offset >>>= 0;
      fits(node, offset, 'extend');
      select(i, p[0], p[1], node, offset);
    }
    getComposedRanges() {
      const i = at(this), now = N.picked(i.doc[ID]);
      if (!now) return [];
      const a = [wrap(now[0]), now[1]], z = [wrap(now[2]), now[3]], [s, e] = i.back ? [z, a] : [a, z];
      const r = { startContainer: s[0], startOffset: s[1], endContainer: e[0], endOffset: e[1], collapsed: s[0] === e[0] && s[1] === e[1] };
      return [new StaticRange(r)];
    }
    getRangeAt(index) {
      need(1, 'getRangeAt', arguments.length);
      const i = at(this);
      if (index >>> 0 || !i.range) throw new DOMException(`Failed to execute 'getRangeAt' on 'Selection': ${index >>> 0} is not a valid index.`, 'IndexSizeError');
      i.out = true;
      return i.range;
    }
    modify(alter = '', direction = '', granularity = '') {
      alter = String(alter).toLowerCase(); direction = String(direction).toLowerCase(); granularity = String(granularity).toLowerCase();
      if (!/^(move|extend)$/.test(alter) || !/^(forward|backward|left|right)$/.test(direction)) return;
      const i = at(this);
      if (!i.range) return;
      const rtl = /^(left|right)$/.test(direction) && leftward(points(i), /^(character|word)$/.test(granularity));
      const back = direction === 'backward' || direction === (rtl ? 'right' : 'left'), was = i.seen;
      N.pickMove(i.doc[ID], alter === 'extend', back, granularity);
      read(i);
      if (i.seen !== was) changed(i.doc);
    }
    removeRange(range) {
      need(1, 'removeRange', arguments.length);
      if (!(range instanceof Range)) throw new TypeError("parameter 1 is not of type 'Range'.");
      const i = at(this);
      if (i.range !== range) throw new DOMException("Failed to execute 'removeRange' on 'Selection': Range not found.", 'NotFoundError');
      clear(i);
    }
    selectAllChildren(node) {
      need(1, 'selectAllChildren', arguments.length);
      fits(node, 0, 'selectAllChildren');
      const i = at(this);
      if (within(node, i.doc)) select(i, node, 0, node, node.nodeType === 1 || node.nodeType === 9 ? node.childNodes.length : nodeLen(node));
    }
    setBaseAndExtent(anchor, anchorOffset, focus, focusOffset) {
      need(4, 'setBaseAndExtent', arguments.length);
      const i = at(this);
      anchorOffset >>>= 0; focusOffset >>>= 0;
      fits(anchor, anchorOffset, 'setBaseAndExtent'); fits(focus, focusOffset, 'setBaseAndExtent');
      if (!within(anchor, i.doc) || !within(focus, i.doc)) return;
      // Of two trees the place that comes later in the document is kept.
      if (rootOf(anchor) !== rootOf(focus)) {
        const [a, f] = [[anchor, anchorOffset], [focus, focusOffset]].map(([n, o]) => outside(i.doc, n[ID], o));
        if (a && f && cmpPoints(a[0], a[1], f[0], f[1]) > 0) { focus = anchor; focusOffset = anchorOffset; }
      }
      select(i, anchor, anchorOffset, focus, focusOffset);
    }
    toString() {
      const i = at(this);
      if (!i.range) return '';
      const el = field(i);
      return el ? fieldText(el) : i.range.collapsed ? '' : N.pickedText(i.doc[ID]);
    }
  }
  const selectionOf = (doc) => { let s = of.get(doc); if (!s) of.set(doc, s = new Selection(KEY, doc)); return s; };
  expose('Selection', Selection);
  I.forSelections.of = selectionOf;
  I.forSelections.field = fieldChanged;
  // The user selected something: in a field, or else in the document told of.
  I.forSelections.told = (id, doc) => {
    if (id !== null) { const el = wrap(id), a = el.selectionStart; fieldChanged(el, a !== null && a !== el.selectionEnd); return; }
    doc = wrap(+doc);
    const i = inner.get(selectionOf(doc));
    read(i);
    changed(doc);
  };
  // Something in here was found that is folded away: it is opened up.
  I.forSelections.reveal = (el) => {
    if (el.getAttribute('hidden') !== null && !(el.localName === 'details')) {
      dispatch(el, trusted(new Event('beforematch', { bubbles: true })));
      if (el.isConnected) el.removeAttribute('hidden');
    } else if (!el.hasAttribute('open')) { el.setAttribute('open', ''); toggled(el, false); }
  };

  // ---------------------------------------------------------------- window.find
  // Only for the document it is asked of: what the user looks for in the window is not told to pages.
  def(g, 'find', function find(text = '', caseSensitive = false, backwards = false, wrapAround = false, wholeWord = false) {
    const doc = g.document, i = at(selectionOf(doc));
    const done = N.find(doc[ID], String(text), !!caseSensitive, !!backwards, !!wrapAround, !!wholeWord);
    if (done) { read(i); changed(doc); }
    return done;
  });

  // ---------------------------------------------------------------- FileSystemEntry
  // The files and folders that were dropped on the page, to be looked through and read. What is not
  // among them is out of reach, and nothing can be changed.
  const nodes = new WeakMap();
  const nodeOf = (e) => nodes.get(e) || (() => { throw new TypeError('Illegal invocation'); })();
  const later = (f, ...a) => { if (typeof f === 'function') soon(() => f(...a)); };
  const made = (C, key, me, n) => { if (key !== KEY) throw new TypeError('Illegal constructor'); nodes.set(me, n); };
  class FileSystem {
    constructor(key, n) { made(FileSystem, key, this, n); }
    get name() { return nodeOf(this).name; }
    get root() { return shown(nodeOf(this).root); }
  }
  class FileSystemEntry {
    constructor(key, n) { made(FileSystemEntry, key, this, n); }
    get isFile() { return !nodeOf(this).kids; }
    get isDirectory() { return !!nodeOf(this).kids; }
    get name() { return nodeOf(this).name; }
    get fullPath() { const n = nodeOf(this); return n.up ? (n.up.up ? shown(n.up).fullPath : '') + '/' + n.name : '/'; }
    get filesystem() { let n = nodeOf(this); while (n.up) n = n.up; return n.system; }
    getParent(ok) { const n = nodeOf(this); later(ok, shown(n.up || n)); }
  }
  class FileSystemFileEntry extends FileSystemEntry {
    file(ok, no) { const n = nodeOf(this); let f; try { f = n.file(); } catch (e) { later(no, new DOMException('The file is gone.', 'NotFoundError')); return; } later(ok, f); }
  }
  // Something in a folder by its path from there, or from the top.
  function look(me, path, options, ok, no, folder) {
    let n = nodeOf(me);
    path = String(path ?? '');
    if (options && options.create) { later(no, new DOMException('It was not possible to change what the user dropped.', 'SecurityError')); return; }
    if (path[0] === '/') while (n.up) n = n.up;
    for (const part of path.split('/')) {
      if (part === '' || part === '.' || !n) continue;
      n = part === '..' ? n.up || n : n.kids ? n.kids.get(part) : undefined;
    }
    if (!n) later(no, new DOMException('A requested file or directory could not be found at the time an operation was processed.', 'NotFoundError'));
    else if (!n.kids === folder) later(no, new DOMException('The path supplied exists, but was not an entry of requested type.', 'TypeMismatchError'));
    else later(ok, shown(n));
  }
  class FileSystemDirectoryEntry extends FileSystemEntry {
    createReader() { return new FileSystemDirectoryReader(KEY, { left: [...nodeOf(this).kids.values()] }); }
    getFile(path, options, ok, no) { look(this, path, options, ok, no, false); }
    getDirectory(path, options, ok, no) { look(this, path, options, ok, no, true); }
  }
  class FileSystemDirectoryReader {
    constructor(key, n) { made(FileSystemDirectoryReader, key, this, n); }
    // No more than a hundred at a time, and none when there are no more.
    readEntries(ok) { later(ok, nodeOf(this).left.splice(0, 100).map(shown)); }
  }
  for (const [k, C] of Object.entries({ FileSystem, FileSystemEntry, FileSystemFileEntry, FileSystemDirectoryEntry, FileSystemDirectoryReader })) expose(k, C);
  const shown = (n) => n.entry || (n.entry = new (n.kids ? FileSystemDirectoryEntry : FileSystemFileEntry)(KEY, n));
  function dropped(files, all, fileOf) {
    const root = { name: '', up: null, kids: new Map() };
    root.system = new FileSystem(KEY, { name: 'dropped', root });
    return files.map((f, i) => {
      if (!Array.isArray(f)) { const n = { name: all[i].name, up: root, kids: null, file: () => all[i] }; root.kids.set(n.name, n); return shown(n); }
      const top = { name: f[0], up: root, kids: new Map() };
      root.kids.set(top.name, top);
      for (const [path, key] of f[1]) {
        const parts = path.split('/'), name = parts.pop();
        let at = top;
        for (const p of parts) { if (!at.kids.has(p)) at.kids.set(p, { name: p, up: at, kids: new Map() }); at = at.kids.get(p); }
        at.kids.set(name, { name, up: at, kids: null, file: () => fileOf(key) });
      }
      return shown(top);
    });
  }

  // ---------------------------------------------------------------- DataTransfer
  // What a list of things says about itself: text by kind, and files. While an event goes on its
  // list can be read, or in `copy` and `cut` written; afterwards it is shut.
  const stores = new WeakMap();
  const kind = (t) => { t = String(t).toLowerCase(); return t === 'text' ? 'text/plain' : t === 'url' ? 'text/uri-list' : t; };
  const store = (d) => stores.get(d) || (() => { throw new TypeError('Illegal invocation'); })();
  class DataTransferItem {
    constructor(key, s, e) { if (key !== KEY) throw new TypeError('Illegal constructor'); stores.set(this, [s, e]); }
    get kind() { const [s, e] = store(this); return s.mode === 'shut' ? '' : e.file ? 'file' : 'string'; }
    get type() { const [s, e] = store(this); return s.mode === 'shut' ? '' : e.type; }
    getAsString(f) { const [s, e] = store(this); if (typeof f === 'function' && s.mode !== 'shut' && !e.file) { const t = e.data; soon(() => f(t)); } }
    getAsFile() { const [s, e] = store(this); return s.mode !== 'shut' && e.file instanceof Blob ? e.file : null; }
    webkitGetAsEntry() { const [s, e] = store(this); return s.mode !== 'shut' && e.entry ? e.entry() : null; }
  }
  class DataTransferItemList {
    constructor(key, s) {
      if (key !== KEY) throw new TypeError('Illegal constructor');
      stores.set(this, s);
      return new Proxy(this, {
        get(t, k) { if (typeof k === 'string' && /^\d+$/.test(k)) return s.mode === 'shut' || !s.list[k] ? undefined : item(s, s.list[k]); const v = Reflect.get(t, k, t); return typeof v === 'function' ? v.bind(t) : v; },
        has(t, k) { return typeof k === 'string' && /^\d+$/.test(k) ? +k < t.length : k in t; },
      });
    }
    get length() { const s = store(this); return s.mode === 'shut' ? 0 : s.list.length; }
    add(data, type) {
      const s = store(this);
      if (s.mode !== 'write') return null;
      let e;
      if (data instanceof Blob) e = { type: data.type, file: data };
      else {
        if (arguments.length < 2) throw new TypeError("parameter 1 is not of type 'File'.");
        e = { type: kind(type), data: String(data) };
        if (s.list.some((o) => !o.file && o.type === e.type)) fail('NotSupportedError');
      }
      s.list.push(e);
      return item(s, e);
    }
    remove(i) { const s = store(this); if (s.mode !== 'write') fail('InvalidStateError'); s.list.splice(i >>> 0, 1); }
    clear() { const s = store(this); if (s.mode === 'write') s.list.length = 0; }
    *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) { const s = store(this); yield item(s, s.list[i]); } }
  }
  const item = (s, e) => e.item || (e.item = new DataTransferItem(KEY, s, e));
  class DataTransfer {
    constructor() {
      const s = { mode: 'write', list: [], items: null, drop: 'none', allowed: 'none' };
      stores.set(this, s);
      s.items = new DataTransferItemList(KEY, s);
    }
    get dropEffect() { return store(this).drop; }
    set dropEffect(v) { if (/^(none|copy|link|move)$/.test(v)) store(this).drop = v; }
    get effectAllowed() { return store(this).allowed; }
    set effectAllowed(v) { if (/^(none|copy|copyLink|copyMove|link|linkMove|move|all|uninitialized)$/.test(v) && store(this).mode === 'write') store(this).allowed = v; }
    get items() { return store(this).items; }
    get types() { const s = store(this), out = s.mode === 'shut' ? [] : s.list.filter((e) => !e.file).map((e) => e.type); if (s.mode !== 'shut' && s.list.some((e) => e.file)) out.push('Files'); return Object.freeze(out); }
    get files() { const s = store(this); return I.forSelections.list(s.mode === 'shut' ? [] : s.list.filter((e) => e.file instanceof Blob).map((e) => e.file)); }
    getData(type) {
      if (!arguments.length) throw new TypeError('1 argument required');
      const s = store(this), k = kind(type), e = s.mode === 'shut' ? null : s.list.find((o) => !o.file && o.type === k);
      if (!e) return '';
      // Of a list of addresses, `URL` asks for the first.
      return String(type).toLowerCase() === 'url' ? (e.data.split(/\r?\n/).find((l) => l && l[0] !== '#') || '') : e.data;
    }
    setData(type, data) {
      if (arguments.length < 2) throw new TypeError('2 arguments required');
      const s = store(this), k = kind(type);
      if (s.mode !== 'write') return;
      const i = s.list.findIndex((o) => !o.file && o.type === k), e = { type: k, data: String(data) };
      if (i < 0) s.list.push(e); else s.list[i] = e;
    }
    clearData(type) { const s = store(this); if (s.mode === 'write') s.list = s.items && Object.assign(s.list, { length: 0 }, s.list.filter((e) => e.file || (type !== undefined && e.type !== kind(type)))) || s.list; }
    setDragImage() {}
  }
  for (const [k, v] of Object.entries({ DataTransfer, DataTransferItem, DataTransferItemList })) expose(k, v);

  // Files of the user's are over the page, which learns what they are only once they are dropped.
  // Each of them is the number of a file, or the name of a folder with what is in it.
  I.forSelections.drag = (files, fileOf, tell) => {
    const d = new DataTransfer(), s = stores.get(d);
    if (files) {
      const all = files.map((f) => (Array.isArray(f) ? new File([], f[0]) : fileOf(f)));
      let root = null;
      const entry = (i) => () => { if (!root) root = dropped(files, all, fileOf); return root[i]; };
      s.list.push(...all.map((file, i) => ({ type: file.type, file, entry: entry(i) })));
    } else s.list.push({ type: '', file: true });
    s.mode = 'read';
    s.allowed = 'all';
    const go = tell(d);
    s.mode = 'shut';
    return go;
  };

  // ---------------------------------------------------------------- copy, cut and paste
  const bytesOf = async (b) => toByteString(new Uint8Array(await b.arrayBuffer()));
  const ofPng = (png) => new File([png], 'image.png', { type: 'image/png' });
  // What is being pasted, which is only to be had while it is.
  function given(s) {
    const now = N.clipPasted();
    if (!now) return;
    if (now[0] !== null) s.list.push({ type: 'text/plain', data: now[0] });
    if (now[1] !== null) s.list.push({ type: 'text/html', data: now[1] });
    if (now[2] !== null) s.list.push({ type: 'image/png', file: ofPng(now[2]) });
  }
  // Tell the page that something is copied, cut or pasted. Answers whether the browser is to see to it itself.
  function clipEvent(type, id) {
    const d = new DataTransfer(), s = stores.get(d);
    if (type === 'paste') { given(s); s.mode = 'read'; }
    s.allowed = 'uninitialized';
    let target = id === null ? null : wrap(id);
    const doc = target ? target.ownerDocument : wrap(N.pickedHand());
    if (!target) { const n = selectionOf(doc).focusNode; target = activeField(doc) || (n ? n.nodeType === 1 ? n : n.parentElement : null) || doc.body || doc.documentElement || doc; }
    const go = dispatch(target, trusted(new ClipboardEvent(type, { bubbles: true, cancelable: true, composed: true, clipboardData: d })));
    s.mode = 'shut';
    // What the page put there goes on the clipboard only if it asked for its own way.
    if (!go && type !== 'paste' && s.list.length) {
      const text = (k) => { const e = s.list.find((o) => !o.file && o.type === k); return e ? e.data : null; };
      const plain = text('text/plain'), html = text('text/html'), address = text('text/uri-list');
      N.clipOffer(plain === null ? address : plain, html);
    }
    return go;
  }
  I.forSelections.clip = clipEvent;

  const picks = (doc) => { const i = at(selectionOf(doc)), el = activeField(doc); if (el && el.selectionStart !== null && el.selectionStart !== el.selectionEnd) return el; return i.range && !i.range.collapsed ? i.range : null; };
  const before = (doc) => { const n = doc.body || doc.documentElement; return !n || !dispatch(n, trusted(new ClipboardEvent('beforecopy', { bubbles: true, cancelable: true }))); };
  const commands = {
    copy: { can: (doc) => N.clipMay() && (!!picks(doc) || before(doc)), run: (doc) => copy(doc, 'copy') },
    cut: { can: (doc) => { if (!N.clipMay()) return false; const p = picks(doc); return (!!p && (p.nodeType === 1 ? !p.readOnly && !p.disabled : !!edited(doc))) || before(doc); }, run: (doc) => copy(doc, 'cut') },
    paste: { can: () => false, run: () => false },
    selectall: { can: () => true, run: (doc) => { const el = activeField(doc); if (el) el.select(); else if (edited(doc)) editor().all(doc, edited(doc)); else if (doc.body) selectionOf(doc).selectAllChildren(doc.body); return true; } },
    unselect: { can: (doc) => !!picks(doc), run: (doc) => { selectionOf(doc).removeAllRanges(); return true; } },
  };
  // Only what the user has just done lets a page write to the clipboard.
  function copy(doc, type) {
    if (!N.clipMay()) return false;
    if (!clipEvent(type, null)) return N.clipPut();
    const p = picks(doc);
    if (!p) return false;
    if (p.nodeType !== 1) {
      const top = type === 'cut' ? edited(doc) : null;
      if (type === 'cut' && !top) return false;
      if (!N.clipPut(N.pickedText(doc[ID]), N.pickedHtml(doc[ID]))) return false;
      if (top) editor().cut(doc);
      return true;
    }
    if (p.type === 'password' || !N.clipPut(fieldText(p), null)) return false;
    if (type === 'cut' && !p.readOnly && !p.disabled) {
      const a = p.selectionStart, v = p.value;
      p.value = v.slice(0, a) + v.slice(p.selectionEnd);
      p.setSelectionRange(a, a);
      dispatch(p, trusted(new InputEvent('input', { bubbles: true, composed: true, inputType: 'deleteByCut' })));
    }
    return true;
  }
  // What is typed, or done by a command, where something is edited is for edit.js.
  const S = I.forSelections, aims = new WeakMap(), editor = () => S.editor();
  S.hostOf = (n) => { const h = N.edHost(n[ID]); return h === null ? null : wrap(h); };
  S.modeOf = (n) => [null, 'plain', 'rich'][N.edMode(n[ID])];
  S.get = (doc) => { const p = N.picked(doc[ID]); return p ? [wrap(p[0]), p[1], wrap(p[2]), p[3]] : null; };
  S.set = (doc, an, ao, fn, fo) => select(at(selectionOf(doc)), an, ao, fn, fo);
  S.colourOf = (text) => N.edColour(text);
  S.tame = (html) => tame(html);
  S.targets = (e, list) => { aims.set(e, list.map(([startContainer, startOffset, endContainer, endOffset]) => new StaticRange({ startContainer, startOffset, endContainer, endOffset }))); return e; };
  // Editors look on the prototype for what an event of input can say, and do without such events if it is not there.
  for (const k of ['data', 'inputType', 'isComposing', 'dataTransfer']) Object.defineProperty(InputEvent.prototype, k, {
    get() { throw new TypeError('Illegal invocation'); }, set(value) { Object.defineProperty(this, k, { value, writable: true, enumerable: true, configurable: true }); }, enumerable: true, configurable: true,
  });
  def(InputEvent.prototype, 'getTargetRanges', function getTargetRanges() { return (aims.get(this) || []).slice(); });
  // An element that is edited gets the focus: the caret goes to its start, unless it is in there already.
  S.enter = (el) => {
    const doc = el.ownerDocument, p = S.get(doc);
    if (p && N.edHost(p[0][ID]) === el[ID] && N.edHost(p[2][ID]) === el[ID]) return;
    const to = N.edAt(el[ID], 0);
    if (to) S.set(doc, wrap(to[2]), to[3], wrap(to[2]), to[3]);
  };
  S.edit = (top, how, data) => {
    if (how.startsWith('compose')) { editor().compose(top, how.slice(7), data || ''); return; }
    if (how !== 'insertFromPaste') { editor().user(top, how, data); return; }
    const d = new DataTransfer(), s = stores.get(d);
    given(s);
    s.mode = 'read';
    editor().user(top, how, s.list.some((e) => e.type === 'text/plain') ? d.getData('text/plain') : null, d);
    s.mode = 'shut';
  };
  // The place that is edited which the selection is in, unless a text field has the keyboard.
  const edited = (doc) => { const p = activeField(doc) ? null : S.get(doc), h = p && N.edHost(p[0][ID]); return p && h !== null && h === N.edHost(p[2][ID]) ? wrap(h) : null; };
  const EDITS = new Set(('backcolor bold createlink defaultparagraphseparator delete fontname fontsize forecolor formatblock forwarddelete hilitecolor indent inserthorizontalrule inserthtml insertimage insertlinebreak ' +
    'insertorderedlist insertparagraph inserttext insertunorderedlist italic justifycenter justifyfull justifyleft justifynone justifyright outdent redo removeformat strikethrough stylewithcss subscript superscript underline undo unlink usecss').split(' '));
  const named = (name) => { const k = String(name).toLowerCase(); return EDITS.has(k) ? k : null; };
  const command = (name) => { name = String(name).toLowerCase(); return Object.hasOwn(commands, name) ? commands[name] : null; };
  Object.entries({
    execCommand(name, ui, value) { if (!arguments.length) throw new TypeError('1 argument required'); const c = command(name), k = named(name); return k ? editor().run(this, k, value) : !!c && c.can(this) && !!c.run(this); },
    queryCommandEnabled(name) { const c = command(name), k = named(name); return k ? editor().enabled(this, k) : !!c && c.can(this); },
    queryCommandSupported(name) { const c = command(name); return !!named(name) || (!!c && c !== commands.paste); },
    queryCommandIndeterm(name) { const k = named(name); return !!k && editor().mixed(this, k); },
    queryCommandState(name) { const k = named(name); return !!k && editor().state(this, k); },
    queryCommandValue(name) { const k = named(name); return k ? editor().value(this, k) : ''; },
  }).forEach(([k, f]) => def(Document.prototype, k, f));

  // ---------------------------------------------------------------- navigator.clipboard
  const KINDS = ['text/plain', 'text/html', 'image/png'];
  class ClipboardItem {
    constructor(data) {
      if (data === null || typeof data !== 'object') throw new TypeError("parameter 1 is not of type 'object'.");
      const keys = Object.keys(data);
      if (!keys.length) throw new TypeError("Failed to construct 'ClipboardItem': Empty dictionary argument");
      stores.set(this, { data: new Map(keys.map((k) => { if (!/^(web )?[\w!#$&^.+-]+\/[\w!#$&^.+-]+$/.test(k)) throw new TypeError(`The type '${k}' is not valid`); return [k.toLowerCase(), data[k]]; })) });
    }
    get types() { return Object.freeze([...store(this).data.keys()]); }
    async getType(type) {
      const d = store(this).data, k = String(type);
      if (!d.has(k)) throw new DOMException(`Failed to execute 'getType' on 'ClipboardItem': The type was not found`, 'NotFoundError');
      const v = await d.get(k);
      return v instanceof Blob ? v : new Blob([String(v)], { type: k });
    }
    static supports(type) { return KINDS.includes(String(type)) || /^web [\w-]+\/[\w.+-]+$/.test(type); }
  }
  const refuse = (what) => { throw new DOMException(what, 'NotAllowedError'); };
  // Whoever asked for leave to read, until the user has answered.
  let waiting = [];
  I.clipAnswer = (yes) => { for (const f of waiting.splice(0)) f(yes); };
  async function mayRead() {
    if (N.clipMayRead()) return;
    if (!N.clipAsk()) refuse('Read permission denied.');
    if (!await new Promise((f) => waiting.push(f))) refuse('Read permission denied.');
  }
  // Only what shows is taken from a page's HTML, no part of it that does anything.
  function tame(html) {
    const d = new DOMParser().parseFromString(html, 'text/html');
    for (const el of d.querySelectorAll('*')) {
      // (An animation could set a link once it is in the page.)
      if (/^(script|style|link|meta|base|iframe|object|embed|template|noscript|set|animate\w*)$/i.test(el.localName)) { el.remove(); continue; }
      // What an address begins with, and tabs and ends of lines within it, count for nothing when it is gone to.
      for (const a of [...el.attributes]) if (/^on/i.test(a.name) || a.name === 'srcdoc' || (/^(href|src|action|formaction|xlink:href)$/i.test(a.name) && /^javascript:/i.test(a.value.replace(/[\x00-\x20]+/g, '')))) el.removeAttribute(a.name);
    }
    return d.body ? d.body.innerHTML : '';
  }
  class Clipboard extends EventTarget {
    constructor(key) { if (key !== KEY) throw new TypeError('Illegal constructor'); super(); }
    async writeText(text) {
      if (!arguments.length) throw new TypeError("Failed to execute 'writeText' on 'Clipboard': 1 argument required, but only 0 present.");
      text = String(text);
      if (!N.clipMay() || !N.clipPut(text, null)) refuse('Write permission denied.');
    }
    async write(items) {
      if (!arguments.length) throw new TypeError("Failed to execute 'write' on 'Clipboard': 1 argument required, but only 0 present.");
      items = [...items];
      for (const i of items) if (!(i instanceof ClipboardItem)) throw new TypeError("Failed to convert value to 'ClipboardItem'.");
      // The leave the user gave by what they did is for now, whatever the page then waits for.
      if (!N.clipMay()) refuse('Write permission denied.');
      if (!items.length) return;
      if (items.length > 1) refuse('Support for multiple ClipboardItems is not implemented.');
      const [one] = items;
      for (const t of one.types) if (!ClipboardItem.supports(t)) refuse(`Type ${t} not supported on write.`);
      const give = async (t) => (one.types.includes(t) ? await one.getType(t) : null);
      const [text, html, png] = await Promise.all(KINDS.map(give));
      for (const [b, t] of [[text, 'text/plain'], [html, 'text/html'], [png, 'image/png']]) if (b && b.type && b.type !== t) refuse(`Type ${b.type} does not match the blob's type`);
      const ok = N.clipPut(text && await text.text(), html && tame(await html.text()), png && await bytesOf(png));
      if (!ok) png ? (() => { throw new DOMException('Failed to read or decode Blob for clipboard item type image/png.', 'DataError'); })() : refuse('Write permission denied.');
    }
    async readText() { await mayRead(); const now = N.clipRead(); return (now && now[0]) || ''; }
    async read() {
      await mayRead();
      const now = N.clipRead() || [null, null, null], data = {};
      if (now[0] !== null) data['text/plain'] = new Blob([now[0]], { type: 'text/plain' });
      if (now[1] !== null) data['text/html'] = new Blob([tame(now[1])], { type: 'text/html' });
      if (now[2] !== null) data['image/png'] = new Blob([now[2]], { type: 'image/png' });
      return Object.keys(data).length ? [new ClipboardItem(data)] : [];
    }
  }
  if (g.isSecureContext) {
    expose('Clipboard', Clipboard);
    expose('ClipboardItem', ClipboardItem);
    const one = new Clipboard(KEY);
    defineProperty(g.navigator, 'clipboard', { get() { return one; }, enumerable: true, configurable: true });
  }
})(globalThis);
