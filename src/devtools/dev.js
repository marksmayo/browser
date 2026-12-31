// The developer tools' end inside the page: brought in (by dom.js, see `__dev`) the first time
// somebody looks. It holds the values the console was shown so that they can be opened later,
// answers what the tools ask about objects, and carries out what they change in the document.
(function (H) {
  const g = globalThis, api = {};
  const node = (id) => H.wrap(id);
  const idOf = (v) => (H.isNode(v) ? v[H.ID] : -1);
  // ---------------------------------------------------------------- values the console holds
  // Each with the object a getter found on its prototypes is to be called on.
  let held = new Map(), next = 1;
  const MOST = 20000;
  const hold = (v, self) => {
    const h = next++;
    held.set(h, [v, self === undefined ? v : self]);
    if (held.size > MOST) for (const k of held.keys()) { held.delete(k); if (held.size <= MOST / 2) break; }
    return h;
  };
  const tag = (v) => { try { return Object.prototype.toString.call(v).slice(8, -1); } catch (e) { return 'Object'; } };
  const ctorName = (v) => { try { const c = v.constructor; return typeof c === 'function' && c.name ? c.name : ''; } catch (e) { return ''; } };
  const isTyped = (v) => ArrayBuffer.isView(v) && !(v instanceof DataView);
  const kindOf = (v) => {
    if (v === null) return 'null';
    const t = typeof v;
    if (t !== 'object') return t;
    if (H.isNode(v)) return 'node';
    if (Array.isArray(v) || isTyped(v)) return 'array';
    if (v instanceof Error) return 'error';
    return 'object';
  };
  const cut = (s, most) => (s.length > most ? s.slice(0, most) + '\u2026' : s);
  const nodeText = (v) => {
    try {
      if (v.nodeType === 1) {
        let s = '<' + v.localName;
        for (const a of Array.from(v.attributes || []).slice(0, 4)) s += ' ' + a.name + (a.value === '' ? '' : '="' + cut(a.value, 30) + '"');
        return s + '>';
      }
      if (v.nodeType === 3) return '#text ' + JSON.stringify(cut(v.nodeValue, 40));
      if (v.nodeType === 8) return '<!--' + cut(v.nodeValue, 40) + '-->';
      return v.nodeName;
    } catch (e) { return '[node]'; }
  };
  const fnText = (v) => {
    let s = '';
    try { s = Function.prototype.toString.call(v); } catch (e) { /* not to be read */ }
    if (/^class\b/.test(s)) return 'class ' + (v.name || '');
    const args = /^[^(]*\(([^)]*)\)/.exec(s);
    return '\u0192 ' + (v.name || '') + '(' + (args ? cut(args[1].replace(/\s+/g, ' '), 40) : '') + ')';
  };
  // A value in a few words; `deep` is how far it may still look into what is inside.
  const brief = (v, deep) => {
    const t = typeof v;
    if (t === 'string') return JSON.stringify(cut(v, 100));
    if (t === 'function') return fnText(v);
    if (t === 'symbol') { try { return v.toString(); } catch (e) { return 'Symbol()'; } }
    if (t === 'bigint') return v + 'n';
    if (v === null || t !== 'object') return Object.is(v, -0) ? '-0' : String(v);
    try {
      if (H.isNode(v)) return nodeText(v);
      if (v instanceof Error) return cut(typeof v.stack === 'string' && v.stack.includes(v.message) ? v.stack : (v.name || 'Error') + ': ' + v.message + (v.stack ? '\n' + v.stack : ''), 4000);
      if (v instanceof Date) return isNaN(v) ? 'Invalid Date' : v.toISOString();
      if (v instanceof RegExp) return String(v);
      const name = ctorName(v), kind = tag(v);
      if (Array.isArray(v) || isTyped(v)) {
        const lead = (Array.isArray(v) && name === 'Array' ? '' : name || kind) + '(' + v.length + ') ';
        if (!deep) return lead + '[\u2026]';
        const items = [];
        for (let i = 0; i < v.length && i < 100 && items.join(', ').length < 80; i++) items.push(i in v ? brief(v[i], deep - 1) : 'empty');
        return lead + '[' + items.join(', ') + (items.length < v.length ? ', \u2026' : '') + ']';
      }
      if (v instanceof Map || v instanceof Set) {
        const lead = kind + '(' + v.size + ') ';
        if (!deep) return lead + '{\u2026}';
        const items = [];
        for (const e of v instanceof Map ? v.entries() : v.values()) {
          if (items.length >= 5) break;
          items.push(v instanceof Map ? brief(e[0], deep - 1) + ' => ' + brief(e[1], deep - 1) : brief(e, deep - 1));
        }
        return lead + '{' + items.join(', ') + (items.length < v.size ? ', \u2026' : '') + '}';
      }
      if (kind === 'Promise') return 'Promise {\u2026}';
      if (v instanceof ArrayBuffer) return 'ArrayBuffer(' + v.byteLength + ')';
      const lead = name && name !== 'Object' ? name + ' ' : '';
      if (!deep) return lead + '{\u2026}';
      const keys = Object.keys(v), items = [];
      for (const k of keys) {
        if (items.length >= 5 || items.join(', ').length > 80) break;
        const d = Object.getOwnPropertyDescriptor(v, k);
        items.push(k + ': ' + (d && d.get ? '(\u2026)' : brief(v[k], deep - 1)));
      }
      return lead + '{' + items.join(', ') + (items.length < keys.length ? ', \u2026' : '') + '}';
    } catch (e) { return '[object]'; }
  };
  // A value as a piece of a message: its words, what kind of thing it is, and how to open it.
  const part = (v, bare) => {
    const k = kindOf(v);
    if (k === 'string' && bare) return { s: v };
    const p = { s: brief(v, 1), k };
    if (k === 'object' || k === 'array' || k === 'function' || k === 'node' || k === 'error') p.h = hold(v);
    if (k === 'node') p.n = idOf(v);
    return p;
  };
  api.part = part;
  // What the page said: for the third argument of the native log.
  api.said = (args, depth) => {
    try { return JSON.stringify({ g: depth, p: args.map((v) => part(v, true)) }); } catch (e) { return undefined; }
  };
  // What is inside a held value: its properties, each as a piece that may be opened in turn.
  api.props = (h) => {
    const at = held.get(h), out = [];
    if (!at) return '[]';
    const [v, self] = at;
    const push = (n, x, dim) => { const p = part(x, false); p.n2 = n; if (dim) p.e = 1; if (p.h) held.get(p.h)[1] = x; out.push(p); };
    try {
      const k = kindOf(v);
      if (k === 'node' && v === self) {
        for (const n of ['nodeType', 'nodeName', 'id', 'className', 'attributes', 'childNodes', 'parentNode', 'textContent', 'isConnected']) {
          let x;
          try { x = v[n]; } catch (e) { continue; }
          if (x !== undefined && !(n === 'id' || n === 'className' ? x === '' : false)) push(n, typeof x === 'string' ? cut(x, 200) : x);
        }
      }
      if (v instanceof Map || v instanceof Set) {
        let i = 0;
        for (const e of v instanceof Map ? v.entries() : v.values()) {
          if (i >= 500) { out.push({ s: '\u2026 ' + (v.size - i) + ' more', k: 'note', n2: '' }); break; }
          if (v instanceof Map) push(brief(e[0], 0) + ' =>', e[1]); else push(String(i), e);
          i++;
        }
      }
      const names = Object.getOwnPropertyNames(v);
      let shown = 0;
      for (const n of names) {
        if (shown >= 1000) { out.push({ s: '\u2026 ' + (names.length - shown) + ' more', k: 'note', n2: '' }); break; }
        const d = Object.getOwnPropertyDescriptor(v, n);
        if (!d) continue;
        shown++;
        if (d.get || d.set) {
          const p = d.get ? { s: '(\u2026)', k: 'getter', n2: n, h } : { s: 'undefined', k: 'undefined', n2: n };
          if (!d.enumerable) p.e = 1;
          out.push(p);
        } else push(n, d.value, !d.enumerable);
      }
      for (const sym of Object.getOwnPropertySymbols(v)) {
        const d = Object.getOwnPropertyDescriptor(v, sym);
        if (d && 'value' in d) push(sym.toString(), d.value, true);
      }
      const proto = Object.getPrototypeOf(v);
      if (proto) out.push({ s: ctorName(proto) || 'Object', k: 'object', h: hold(proto, self), n2: '[[Prototype]]', e: 1 });
    } catch (e) { out.push({ s: String(e), k: 'error', n2: '' }); }
    return JSON.stringify(out);
  };
  // Call a getter of a held value (found on it or on one of its prototypes) on the object it belongs to.
  api.getter = (h, name) => {
    const at = held.get(h);
    if (!at) return '{}';
    let p;
    try {
      const d = Object.getOwnPropertyDescriptor(at[0], name);
      p = part(d && d.get ? d.get.call(at[1]) : at[1][name], false);
    } catch (e) { p = { s: '[' + (e && e.name || 'Error') + ': ' + (e && e.message) + ']', k: 'error' }; }
    p.n2 = name;
    return JSON.stringify(p);
  };
  api.forget = () => { held = new Map(); };
  // ---------------------------------------------------------------- what is typed into the console
  let chosen = -1, last, armed = 0, skip = false;
  const was = g.__inspect;
  const answer = (v) => '\u0001' + JSON.stringify({ p: [part(v, false)] });
  g.__inspect = (v) => {
    // Arming is itself something asked of the page, whose answer is not the one waited for.
    if (skip) { skip = false; return was(v); }
    if (!armed) return was(v);
    const waits = armed === 2;
    armed = 0;
    if (waits && v && typeof v.then === 'function') {
      v.then((x) => { last = x; H.log(answer(x), 'dev:answer'); }, (e) => { H.log('Uncaught (in promise) ' + brief(e, 1), 'error'); });
      return '\u0001{}';
    }
    last = v;
    return answer(v);
  };
  // Before something typed is worked out: which element is in hand, and whether its answer is to be waited for.
  api.pre = (sel, waits) => { chosen = sel; armed = waits ? 2 : 1; skip = true; };
  api.post = () => { armed = 0; skip = false; };
  const line = {
    $0: { get() { return chosen >= 0 ? node(chosen) : undefined; } },
    $_: { get() { return last; } },
    $: { value: (sel, from) => (from || g.document).querySelector(sel) },
    $$: { value: (sel, from) => Array.from((from || g.document).querySelectorAll(sel)) },
    copy: { value: (v) => { H.log(typeof v === 'string' ? v : H.isNode(v) ? (v.outerHTML || v.nodeValue || '') : (() => { try { return JSON.stringify(v, null, 2); } catch (e) { return String(v); } })(), 'dev:copy'); } },
    clear: { value: () => { H.log('', 'dev:clear'); } },
    keys: { value: (o) => Object.keys(o) },
    values: { value: (o) => Object.values(o) },
    dir: { value: (v) => g.console.dir(v) },
    inspect: { value: (v) => { if (H.isNode(v)) H.log(String(idOf(v)), 'dev:inspect'); return v; } },
  };
  // The helpers of the console's own line, where the page has nothing of the same name.
  for (const k in line) {
    if (k in g) continue;
    try { Object.defineProperty(g, k, Object.assign({ configurable: true, enumerable: false }, 'value' in line[k] ? { writable: true } : {}, line[k])); } catch (e) { /* the page's own stays */ }
  }
  const WORDS = 'await async break case catch class const continue debugger default delete do else export extends false finally for function if import in instanceof let new null return super switch this throw true try typeof undefined var void while with yield'.split(' ');
  // What could come next where the typing stands: the names that begin as the last word does.
  api.complete = (src) => {
    let base, prefix, names = [];
    const m = /((?:[A-Za-z_$][\w$]*|\))(?:\s*\??\.\s*[A-Za-z_$][\w$]*)*)\s*\??\.\s*([\w$]*)$/.exec(src);
    try {
      if (m) {
        if (m[1][0] === ')') return '{"at":0,"list":[]}';
        const path = m[1].split(/\s*\??\.\s*/);
        prefix = m[2];
        base = path[0] === 'this' ? g : path[0] in g ? g[path[0]] : WORDS.includes(path[0]) ? undefined : H.eval('typeof ' + path[0] + " === 'undefined' ? undefined : " + path[0]);
        for (const k of path.slice(1)) { if (base === null || base === undefined) break; base = base[k]; }
        if (base === null || base === undefined) return '{"at":0,"list":[]}';
      } else {
        const w = /[A-Za-z_$][\w$]*$/.exec(src);
        if (!w || /[\w$.]\s+$/.test(src.slice(0, w.index)) && /\b(?:var|let|const|function|class)\s+$/.test(src.slice(0, w.index))) return '{"at":0,"list":[]}';
        prefix = w[0];
        base = g;
        names = WORDS.concat(Object.keys(line));
      }
      const seen = new Set();
      for (let o = Object(base), n = 0; o && n < 20; o = Object.getPrototypeOf(o), n++) {
        for (const k of Object.getOwnPropertyNames(o)) if (!seen.has(k)) { seen.add(k); names.push(k); }
      }
    } catch (e) { return '{"at":0,"list":[]}'; }
    const low = prefix.toLowerCase();
    const list = Array.from(new Set(names)).filter((k) => /^[A-Za-z_$][\w$]*$/.test(k) && k.length > prefix.length && k.toLowerCase().startsWith(low) && (base !== g || !/^__/.test(k) || prefix.startsWith('__')));
    // Those written as typed come first, then the shorter.
    list.sort((a, b) => (b.startsWith(prefix) - a.startsWith(prefix)) || (a.length - b.length) || (a < b ? -1 : 1));
    return JSON.stringify({ at: prefix.length, list: list.slice(0, 60) });
  };
  // ---------------------------------------------------------------- changing the document
  const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/"/g, '&quot;');
  api.attrText = (id, name) => { const el = node(id); return el.hasAttribute(name) ? name + (el.getAttribute(name) === '' ? '' : '="' + esc(el.getAttribute(name)) + '"') : ''; };
  // Attributes as typed (`a="b" c`) take the place of one attribute, or are added.
  api.setAttrs = (id, old, text) => {
    const el = node(id), t = g.document.createElement('template');
    t.innerHTML = '<span ' + text + '></span>';
    const made = t.content.firstChild;
    if (old && !(made && made.hasAttribute && made.hasAttribute(old))) el.removeAttribute(old);
    if (made && made.attributes) for (const a of Array.from(made.attributes)) el.setAttribute(a.name, a.value);
    return '';
  };
  api.text = (id) => { const n = node(id); return n.nodeType === 1 ? n.textContent : n.nodeValue; };
  api.setText = (id, text) => { const n = node(id); if (n.nodeType === 1) n.textContent = text; else n.nodeValue = text; return ''; };
  api.html = (id) => { const n = node(id); return n.nodeType === 1 ? n.outerHTML : n.nodeType === 8 ? '<!--' + n.nodeValue + '-->' : n.nodeType === 10 ? '<!DOCTYPE ' + n.name + '>' : String(n.nodeValue); };
  api.setHtml = (id, text) => {
    const n = node(id);
    if (n.nodeType === 1) { if (n === g.document.documentElement || !n.parentNode) n.innerHTML = text; else n.outerHTML = text; }
    else if (n.nodeType === 8) n.nodeValue = text.replace(/^<!--|-->$/g, '');
    else n.nodeValue = text;
    return '';
  };
  api.remove = (id) => { const n = node(id); if (n.parentNode) n.parentNode.removeChild(n); return ''; };
  api.style = (id, text) => { const el = node(id); if (text.trim()) el.setAttribute('style', text); else el.removeAttribute('style'); return ''; };
  // A sheet's text has been changed by the tools: only the rules that differ are taken out and put in.
  const rewrite = (sh, text) => {
    const want = H.splitRules(text), have = Array.from(sh.cssRules, (r) => r.cssText);
    let a = 0, b = 0;
    while (a < want.length && a < have.length && want[a] === have[a]) a++;
    while (b < want.length - a && b < have.length - a && want[want.length - 1 - b] === have[have.length - 1 - b]) b++;
    for (let i = have.length - b - 1; i >= a; i--) sh.deleteRule(i);
    for (let i = a; i < want.length - b; i++) sh.insertRule(want[i], i);
  };
  api.sheet = (id, text) => { const sh = node(id).sheet; if (!sh) throw new Error('The element has no sheet'); rewrite(sh, text); return ''; };
  // The tools' own sheet, for the rules made in them: the document adopts it. Answers its text as it now is.
  let own = null;
  api.own = (text) => {
    if (!own) { own = new g.CSSStyleSheet(); g.document.adoptedStyleSheets = Array.from(g.document.adoptedStyleSheets || []).concat([own]); }
    own.replaceSync(text);
    return Array.from(own.cssRules, (r) => r.cssText).join('\n');
  };
  // ---------------------------------------------------------------- what the page keeps
  const store = (session) => (session ? g.sessionStorage : g.localStorage);
  api.kept = () => { try { const s = g.sessionStorage, out = []; for (let i = 0; i < s.length; i++) out.push([s.key(i), s.getItem(s.key(i))]); return JSON.stringify(out); } catch (e) { return '[]'; } };
  api.keep = (session, name, value) => { store(session).setItem(name, value); return ''; };
  api.unkeep = (session, name) => { if (name === null) store(session).clear(); else store(session).removeItem(name); return ''; };
  api.databases = () => { try { return JSON.stringify(H.databases()); } catch (e) { return '[]'; } };
  api.count = () => JSON.stringify({ held: held.size });
  return api;
})
