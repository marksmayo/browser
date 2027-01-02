// Editing: what typing, deleting and the commands of `execCommand` do to the elements that can be
// edited (https://w3c.github.io/editing/). This is read when something is first edited. Where a
// caret can stand is worked out on the native side (`stops.rs`); what the document becomes, here.
// Every change is written down as it is made, so that it can be undone.
(function (g) {
  'use strict';
  const I = g.__later, { N, ID, wrap, dispatch } = I, S = I.forSelections;
  const { indexOf, nodeLen, cmpPoints, modeOf, hostOf, activeField } = S;
  const { Node, Map, Set, WeakMap, InputEvent, String, URL } = g;
  const style = (el) => S.styleOf(el);
  const P = Node.prototype, { insertBefore, removeChild, cloneNode } = P, { getAttribute, setAttribute, removeAttribute } = g.Element.prototype, replaceData = g.CharacterData.prototype.replaceData;
  const attr = (el, k) => getAttribute.call(el, k);
  const isText = (n) => n.nodeType === 3;
  const isEl = (n) => n !== null && n !== undefined && n.nodeType === 1;
  const tagOf = (n) => (isEl(n) ? n.localName : '');
  const isBr = (n) => tagOf(n) === 'br';
  const THINGS = /^(img|canvas|iframe|object|embed|video|audio|input|select|textarea|button|progress|meter|svg|hr)$/;
  const isThing = (n) => isEl(n) && (THINGS.test(n.localName) || attr(n, 'contenteditable') === 'false');
  const isBlock = (n) => isEl(n) && !/^(inline|none|contents|ruby)/.test(style(n).display);
  const isList = (n) => /^(ul|ol)$/.test(tagOf(n));
  const isCell = (n) => /^(td|th|caption)$/.test(tagOf(n));
  const kids = (n) => Array.from(n.childNodes);

  // ---------------------------------------------------------------- changes
  // What was done since an edit began, each step with the way back; and places that are to stay
  // where they are while the document changes around them.
  let steps = [], held = [];
  const point = (n, o, later = false) => { const p = { n, o, later }; held.push(p); return p; };
  const step = (redo, undo) => { redo(); steps.push([redo, undo]); };
  function put(node, parent, before = null) {
    const was = node.parentNode, next = node.nextSibling;
    if (before === node) return node;
    const inside = held.filter((p) => node.contains(p.n)).map((p) => [p, p.n, p.o]);
    if (was) { const i = indexOf(node); for (const p of held) if (p.n === was && p.o > i) p.o--; }
    step(() => insertBefore.call(parent, node, before), () => { if (was) insertBefore.call(was, node, next && next.parentNode === was ? next : null); else if (node.parentNode) removeChild.call(node.parentNode, node); });
    const i = indexOf(node);
    for (const p of held) if (p.n === parent && p.o > i && !inside.some((x) => x[0] === p)) p.o++;
    for (const [p, n, o] of inside) { p.n = n; p.o = o; }
    return node;
  }
  function take(node) {
    const was = node.parentNode, next = node.nextSibling;
    if (!was) return;
    const i = indexOf(node);
    for (const p of held) if (node.contains(p.n)) { p.n = was; p.o = i; } else if (p.n === was && p.o > i) p.o--;
    step(() => { if (node.parentNode) removeChild.call(node.parentNode, node); }, () => insertBefore.call(was, node, next && next.parentNode === was ? next : null));
  }
  function write(text, at, count, data) {
    const old = text.data.slice(at, at + count);
    for (const p of held) if (p.n === text) { if (p.o >= at + count && (p.o > at || p.later)) p.o += data.length - count; else if (p.o > at) p.o = at; }
    step(() => replaceData.call(text, at, count, data), () => replaceData.call(text, at, data.length, old));
  }
  function say(el, name, value) {
    const old = attr(el, name);
    if (old === value) return;
    const set = (v) => (v === null ? removeAttribute.call(el, name) : setAttribute.call(el, name, v));
    step(() => set(value), () => set(old));
  }
  const make = (near, tag) => near.ownerDocument.createElement(tag);
  const unwrap = (el) => { const all = kids(el); for (const c of all) put(c, el.parentNode, el); take(el); return all; };
  function rename(el, tag, keep) {
    const out = make(el, tag);
    if (keep) for (const a of Array.from(el.attributes)) setAttribute.call(out, a.name, a.value);
    put(out, el.parentNode, el);
    for (const c of kids(el)) put(c, out);
    take(el);
    return out;
  }
  // Part a text in two, and answer the second.
  function part(text, at) {
    const rest = text.ownerDocument.createTextNode(text.data.slice(at)), on = held.filter((p) => p.n === text && (p.o > at || (p.o === at && p.later))).map((p) => [p, p.o - at]);
    write(text, at, text.data.length - at, '');
    put(rest, text.parentNode, text.nextSibling);
    for (const [p, o] of on) { p.n = rest; p.o = o; }
    return rest;
  }
  // The same place between two nodes: a text that it is within is parted.
  function between(n, o) {
    if (!isText(n)) return [n, o];
    const i = indexOf(n);
    if (o === 0) return [n.parentNode, i];
    if (o < n.data.length) part(n, o);
    return [n.parentNode, i + 1];
  }
  // Part everything around a place, up to `top`, which is parted as well. Answers the later half.
  function cleave(n, o, top) {
    let [p, i] = between(n, o), right = null;
    for (;;) {
      right = cloneNode.call(p, false);
      const rest = kids(p).slice(i), up = p.parentNode;
      put(right, up, p.nextSibling);
      for (const c of rest) put(c, right);
      if (p === top) return right;
      [p, i] = [up, indexOf(right)];
    }
  }

  // ---------------------------------------------------------------- places
  // Where a place comes to, with what is before and after it there.
  function at(p) {
    const a = N.edAt(p.n[ID], p.o);
    if (!a) return null;
    const side = (k) => (a[k] === '' ? null : { c: a[k], n: wrap(a[k + 1]), o: a[k + 2], zn: wrap(a[k + 3]), zo: a[k + 4], mark: a[k + 5] < 0 ? null : wrap(a[k + 5]) });
    return { i: a[0], last: a[1], n: wrap(a[2]), o: a[3], prev: side(4), next: side(10) };
  }
  const go = (p, back, by) => { const a = N.edStep(p.n[ID], p.o, back, by); return a ? { n: wrap(a[0]), o: a[1] } : null; };
  const blockOf = (n, host) => { let b = isText(n) ? n.parentNode : n; while (b !== host && !isBlock(b)) b = b.parentNode; return b; };
  const closest = (n, host, test) => { for (let k = n; k && k !== host; k = k.parentNode) if (test(k)) return k; return null; };
  const joins = (n) => !/^(pre|pre-wrap|break-spaces)$/.test(style(isText(n) ? n.parentNode : n).whiteSpace);
  // Is there nothing in here that shows? A `<br>` counts, unless told otherwise.
  function blank(n, brs = true) {
    if (isText(n)) return n.data === '' || (!/[^ \t\n\r\f]/.test(n.data) && n.parentNode !== null && joins(n));
    if (isBr(n)) return !brs;
    if (!isEl(n)) return n.nodeType !== 11 || kids(n).every((c) => blank(c, brs));
    return !isThing(n) && kids(n).every((c) => blank(c, brs));
  }
  // Take an element away that nothing is left in, and those around it that only held it.
  function prune(n, stop) {
    while (n && n !== stop && n.parentNode && !isCell(n) && !/^(tr|tbody|thead|tfoot|table)$/.test(tagOf(n)) && blank(n)) { const up = n.parentNode; take(n); n = up; }
  }
  // A block with nothing in it has no height: it is held open by a `<br>`.
  function prop(block, where = block) {
    if (!blank(block)) return;
    for (const c of kids(where)) take(c);
    put(make(where, 'br'), where);
  }
  // The `<br>` that holds an empty line open at a place, which goes as soon as there is something on it.
  function holder(a) {
    const br = a.next && a.next.mark;
    if (!isBr(br) || (a.prev && a.prev.c !== '\n')) return null;
    let n = br;
    while (!n.nextSibling && !isBlock(n.parentNode) && modeOf(n.parentNode)) n = n.parentNode;
    let next = n.nextSibling;
    while (next && blank(next)) next = next.nextSibling;
    return !next || isBlock(next) ? br : null;
  }
  // Of several spaces in a row, and of one at the end of a line, only some may be of the kind that
  // is dropped there.
  function even(text, o, typed) {
    if (!isText(text) || !text.isConnected || !joins(text)) return;
    const d = text.data, sp = (c) => c === ' ' || c === '\u00A0' || c === '\n' || c === '\t';
    let a = o, z = o;
    while (a > 0 && sp(d[a - 1])) a--;
    while (z < d.length && sp(d[z])) z++;
    if (a < z) {
      const from = at({ n: text, o: a }), to = at({ n: text, o: z });
      const first = a === 0 && (!from || !from.prev || from.prev.c === '\n' || / /.test(from.prev.c)), last = z === d.length && (typed || !to || !to.next || to.next.c === '\n' || z - a > 1);
      let out = '';
      for (let i = a; i < z; i++) out += (z - a > 1 && (i - a) % 2 === 0) || (i === a && first) || (i === z - 1 && last) ? '\u00A0' : ' ';
      if (out !== d.slice(a, z)) for (let i = a; i < z; i++) if (d[i] !== out[i - a]) { const keep = held.filter((p) => p.n === text).map((p) => [p, p.o]); write(text, i, 1, out[i - a]); for (const [p, k] of keep) p.o = k; }
    }
    // The next text on the line may begin with a space that this one's now swallows.
    if (z === d.length && / $/.test(text.data)) {
      let n = text;
      while (n && !n.nextSibling && !isBlock(n.parentNode)) n = n.parentNode;
      n = n && n.nextSibling;
      while (isEl(n) && n.firstChild && !isBlock(n)) n = n.firstChild;
      if (n && isText(n) && n.data[0] === ' ') write(n, 0, 1, '\u00A0');
    }
  }

  // ---------------------------------------------------------------- what is being edited
  // Of each document: what can be undone and redone, and how what is typed next is to look.
  const states = new WeakMap();
  const stateOf = (doc) => { let s = states.get(doc); if (!s) states.set(doc, s = { undo: [], redo: [], css: false, block: 'div', look: null, open: null }); return s; };
  const keyOf = (doc) => { const p = S.get(doc); return p ? [p[0][ID], p[1], p[2][ID], p[3]].join() : ''; };
  const lookOf = (doc) => { const s = stateOf(doc); return s.look && s.look.key === keyOf(doc) ? s.look : null; };
  function lookNext(doc, look) { const s = stateOf(doc); s.look = look && (look.props.size || look.chain.length) ? Object.assign(look, { key: keyOf(doc) }) : null; }

  // The selection in order, as two places that are kept up to date.
  function chosen(doc) {
    const p = S.get(doc);
    if (!p) return null;
    const back = cmpPoints(p[0], p[1], p[2], p[3]) > 0, [a, z] = back ? [[p[2], p[3]], [p[0], p[1]]] : [[p[0], p[1]], [p[2], p[3]]];
    const empty = a[0] === z[0] && a[1] === z[1];
    return { a: point(a[0], a[1], !empty), z: point(z[0], z[1]), back, empty, doc };
  }
  function choose(s, a = s.a, z = s.z) { s.back ? S.set(s.doc, z.n, z.o, a.n, a.o) : S.set(s.doc, a.n, a.o, z.n, z.o); }
  // The caret, where it stands after an edit.
  function stand(s, n, o) { const a = at({ n, o }), p = a && a.next && a.next.mark !== null && a.prev && a.prev.c !== '\n' ? a : a || { n, o }; S.set(s.doc, p.n, p.o, p.n, p.o); }

  // Do something to what is selected, as one thing that can be undone. Typing in a row is one.
  function act(doc, kind, f) {
    const before = S.get(doc), host = before && hostOf(before[0]), st = stateOf(doc);
    if (!host) return false;
    [steps, held] = [[], []];
    const from = keyOf(doc);
    let done = false;
    const mine = steps;
    try { done = f(chosen(doc), host, st) !== false; } finally {
      held = [];
      if (mine.length) {
        const after = S.get(doc), last = st.undo[st.undo.length - 1];
        st.redo.length = 0;
        if (kind && last && last.kind === kind && last.key === from) { last.steps.push(...mine); last.after = after; last.key = keyOf(doc); } else {
          st.undo.push({ kind, steps: mine, before, after, host, key: keyOf(doc) });
          if (st.undo.length > 1000) st.undo.shift();
        }
      }
      steps = [];
    }
    return done;
  }
  // What was done in something that is no longer there cannot be undone.
  const past = (doc, k) => { const all = stateOf(doc)[k]; while (all.length && !all[all.length - 1].host.isConnected) all.pop(); return all.length > 0; };
  function turn(doc, back) {
    past(doc, back ? 'undo' : 'redo');
    const st = stateOf(doc), e = (back ? st.undo : st.redo).pop();
    if (!e) return null;
    const list = back ? e.steps.slice().reverse() : e.steps;
    // What scripts have changed since may not fit any more; the rest still goes.
    for (const s of list) try { s[back ? 1 : 0](); } catch (x) { /* it is gone */ }
    (back ? st.redo : st.undo).push(e);
    e.kind = '';
    const p = back ? e.before : e.after;
    if (p && p[0].isConnected && p[2].isConnected) S.set(doc, p[0], Math.min(p[1], nodeLen(p[0])), p[2], Math.min(p[3], nodeLen(p[2])));
    return e.host;
  }

  // ---------------------------------------------------------------- deleting
  const INHERITED = ['color', 'font-family', 'font-size', 'font-style', 'font-weight', 'font-variant', 'letter-spacing', 'line-height', 'text-align', 'text-indent', 'text-transform', 'white-space', 'word-spacing'];
  const OWN = { h1: 1, h2: 1, h3: 1, h4: 1, h5: 1, h6: 1, pre: 1, th: 1, center: 1, address: 1 };
  // How the text of a block looks by what the page says of it, for when it comes to stand in another:
  // what it only has from around it, or by being what it is, does not count.
  function looks(block) {
    const s = style(block), up = isEl(block.parentNode) ? style(block.parentNode) : null, out = {};
    for (const k of INHERITED) { const v = s.getPropertyValue(k); if (!up || v !== up.getPropertyValue(k)) out[k] = v; }
    // What the block is by itself it leaves behind.
    if (OWN[tagOf(block)]) for (const k of ['font-size', 'font-weight', 'font-family', 'white-space', 'font-style', 'text-align', 'line-height']) if (!block.style.getPropertyValue(k)) delete out[k];
    const back = block.style.backgroundColor;
    if (back) out['background-color'] = back;
    return [out, block];
  }
  function dress(nodes, [was, from], block) {
    const now = style(block), add = [];
    for (const k in was) if (was[k] !== now.getPropertyValue(k)) add.push([k, from.style.getPropertyValue(k) || was[k]]);
    if (!add.length) return nodes;
    return nodes.map((n) => {
      if (isBr(n) || blank(n)) return n;
      let el = n;
      if (isText(n)) { el = make(n, 'span'); put(el, n.parentNode, n); put(n, el); }
      const s = cloneNode.call(el, false);
      for (const [k, v] of add) if (!s.style.getPropertyValue(k)) s.style.setProperty(k, v);
      say(el, 'style', s.getAttribute('style'));
      return el;
    });
  }
  // The nodes of a line from a child of a block on, and the `<br>` that ends it.
  function lineFrom(first) {
    const out = [];
    let n = first;
    while (n && !isBr(n) && !isBlock(n)) { out.push(n); n = n.nextSibling; }
    return [out, isBr(n) ? n : null];
  }
  const childOf = (top, n) => { while (n && n.parentNode !== top) n = n.parentNode; return n; };

  // Delete what is between two places, and bring what follows on the last line to the first. Answers
  // where that leaves the caret, and the elements its text was in that went with it.
  function erase(from, to, host) {
    const A = at(from), Z = at(to);
    if (!A || !Z || A.i >= Z.i) return null;
    // How the first of the text looked.
    const chain = [];
    for (let n = A.next.c === '\n' ? A.n : A.next.n; n && n !== host && !isBlock(n); n = n.parentNode) if (isEl(n) && n.localName !== 'a' && !isThing(n)) chain.unshift(n);
    const a = point(A.n, A.o), z = point(Z.n, Z.o, true);
    const first = blockOf(a.n, host), last = blockOf(z.n, host);
    const cellA = closest(a.n, host, isCell), cellZ = closest(z.n, host, isCell);
    // A table all of which is selected goes as a whole.
    const table = cellA && cellZ && cellA !== cellZ ? closest(a.n, host, (n) => tagOf(n) === 'table') : null;
    if (table && table.contains(z.n)) {
      const t = at({ n: table, o: 0 }), e = at({ n: table, o: nodeLen(table) });
      if (t && e && A.i <= t.i && Z.i >= e.i) { const up = table.parentNode, p = point(up, indexOf(table)); take(table); prop(blockOf(up, host)); return { p, chain: [] }; }
    }
    const outside = cmpPoints(a.n, a.o, z.n, z.o) < 0 ? wholly(a, z, host) : [];
    if (a.n === z.n && isText(a.n)) write(a.n, a.o, z.o - a.o, ''); else {
      if (isText(a.n)) write(a.n, a.o, a.n.data.length - a.o, '');
      if (isText(z.n)) write(z.n, 0, z.o, '');
    }
    for (const n of outside) if (n.isConnected) {
      if (isCell(n) || /^(tr|tbody|thead|tfoot)$/.test(tagOf(n))) { if (isCell(n)) for (const c of kids(n)) take(c); } else take(n);
    }
    if (first !== last && cellA === cellZ && first.isConnected && last.isConnected) {
      // What is left of the last line.
      const start = isText(z.n) || z.n !== last ? childOf(last, z.n) : last.childNodes[z.o] || null;
      let [line, br] = start ? lineFrom(start) : [[], null];
      line = line.filter((n) => !isText(n) || n.data !== '');
      const look = looks(last), real = line.some((n) => !blank(n));
      const empty = blank(first, false), ref = a.n === first ? first.childNodes[a.o] || null : childOf(first, a.n).nextSibling;
      if (real) {
        if (empty) for (const b of Array.from(first.querySelectorAll('br'))) take(b);
        const before = ref && ref.parentNode === first ? ref : null;
        for (const n of line) put(n, first, before);
        dress(line, look, first);
      }
      if (br && (real || last !== host)) take(br);
      prop(first);
      if (last !== host) prune(last, host);
      if (last.isConnected && last !== host && br && blank(last)) prune(last, host);
    }
    for (const p of [a, z]) { const n = p.n; if (n !== host && !isBlock(n) && n.isConnected && blank(n)) prune(n, blockOf(n, host)); }
    if (first.isConnected) prop(first);
    if (cellZ && cellZ !== cellA && cellZ.isConnected && blank(cellZ)) for (const c of kids(cellZ)) take(c);
    const now = at(a) || a;
    even(now.n, now.o);
    return { p: a, chain: chain.filter((el) => !el.contains(a.n)) };
  }
  // What lies wholly between two places, the outermost of it.
  function wholly(a, z, host) {
    const out = [];
    const walk = (n) => {
      for (const c of kids(n)) {
        const i = indexOf(c);
        if (cmpPoints(n, i + 1, a.n, a.o) <= 0) continue;
        if (cmpPoints(n, i, z.n, z.o) >= 0) return;
        const tabled = /^(table|tbody|thead|tfoot|tr)$/.test(tagOf(c)) && (c.contains(a.n) || c.contains(z.n));
        if (!tabled && cmpPoints(n, i, a.n, a.o) >= 0 && cmpPoints(n, i + 1, z.n, z.o) <= 0) out.push(c); else walk(c);
      }
    };
    walk(host);
    return out;
  }
  // Delete what is selected. Answers where the caret is then, with how what is typed next looks.
  function clear(s, host) {
    if (s.empty) return { p: s.a, chain: [] };
    const e = erase(s.a, s.z, host);
    return e || { p: s.a, chain: [] };
  }
  const MARK = /\p{M}$/u;
  // What a press of Backspace or Delete takes away when nothing is selected: two places.
  function reach(p, back, by) {
    const a = at(p);
    if (!a) return null;
    let side = back ? a.prev : a.next;
    if (!side || (!back && a.i === a.last)) return null;
    const q = go(a, back, by);
    if (!q) return null;
    const b = at(q);
    // Of a letter with marks on it only the last mark goes.
    if (back && by === 'character' && isText(a.n) && a.o > 1) {
      const c = Array.from(a.n.data.slice(0, a.o)).pop();
      if (MARK.test(c) && !/[\uFE0E\uFE0F\u20E3]/.test(c)) return [{ n: a.n, o: a.o - c.length }, { n: a.n, o: a.o }, a];
    }
    return back ? [b, a, a] : [a, b, a];
  }
  function remove(s, host, back, by) {
    if (!s.empty) {
      const e = clear(s, host);
      stand(s, e.p.n, e.p.o);
      lookNext(s.doc, { props: new Map(), chain: e.chain });
      return steps.length > 0 || null;
    }
    const a = at(s.a), block = blockOf(a.n, host);
    if (back && !a.prev) {
      const li = closest(block, host, (n) => tagOf(n) === 'li');
      if (li && blank(li, false)) { const p = leave(li, host); stand(s, p.n, p.o); return true; }
      if (blank(host, false) && host.firstElementChild && !isBr(host.firstChild)) { for (const c of kids(host)) take(c); S.set(s.doc, host, 0, host, 0); return true; }
      return null;
    }
    const r = reach(s.a, back, by);
    if (!r) return null;
    // Beside something that stands on a line of its own, that goes, and the line stays.
    if (by === 'character' && (back ? a.prev : a.next).c === '\n') {
      const far = back ? r[0].prev : r[1].next, thing = far && far.mark;
      if (isThing(thing) && isBlock(thing)) { take(thing); choose(s, s.a, s.a); return true; }
    }
    if (closest(r[0].n, host, isCell) !== closest(r[1].n, host, isCell)) return null;
    const e = erase(r[0], r[1], host);
    if (!e) return null;
    stand(s, e.p.n, e.p.o);
    lookNext(s.doc, { props: new Map(), chain: e.chain });
    return true;
  }

  // ---------------------------------------------------------------- typing
  // Put text where the caret is. Answers the places before and after it.
  function type(s, host, text) {
    const look = s.empty ? lookOf(s.doc) : null;
    let p = s.a, chain = look ? look.chain : [];
    if (!s.empty) { const e = clear(s, host); [p, chain] = [e.p, e.chain]; }
    const a = at(p) || p;
    let n = a.n, o = a.o;
    // At either end of a link, what is typed is no part of it.
    const link = closest(n, host, (k) => tagOf(k) === 'a');
    if (link) {
      const end = (k, i, far) => { for (; k !== link; i = indexOf(k) + (far ? 1 : 0), k = k.parentNode) if (far ? i < nodeLen(k) : i > 0) return false; return far ? i >= nodeLen(k) : i === 0; };
      if (end(n, o, true)) [n, o] = [link.parentNode, indexOf(link) + 1]; else if (end(n, o, false)) [n, o] = [link.parentNode, indexOf(link)];
    }
    const br = a.next ? holder(a) : null;
    if (chain.length) {
      let [up, i] = between(n, o);
      for (const el of chain) { const c = cloneNode.call(el, false); removeAttribute.call(c, 'id'); put(c, up, up.childNodes[i] || null); [up, i] = [c, 0]; }
      n = host.ownerDocument.createTextNode(''); put(n, up); o = 0;
    } else if (look && look.props.size) {
      const [up, i] = between(n, o);
      n = host.ownerDocument.createTextNode(''); put(n, up, up.childNodes[i] || null); o = 0;
    } else if (!isText(n)) {
      const was = n.childNodes[o - 1], next = n.childNodes[o];
      if (was && isText(was)) [n, o] = [was, was.data.length]; else if (next && isText(next)) [n, o] = [next, 0]; else {
        const t = host.ownerDocument.createTextNode('');
        put(t, n, next || null); [n, o] = [t, 0];
      }
    }
    if (br) take(br);
    write(n, o, 0, text);
    const from = point(n, o), to = point(n, o + text.length);
    // White space at the end of the line that did not show is not to show now.
    const rest = n.data.slice(to.o);
    if (rest && !/[^ \t\n\r\f]/.test(rest) && joins(n) && a.next && a.next.c === '\n') write(n, to.o, rest.length, '');
    if (!text.includes('\t')) { even(n, o, true); if (text !== ' ') even(n, o + text.length, true); }
    if (look && look.props.size) for (const [k, v] of look.props) paint({ a: from, z: to, doc: s.doc }, host, k, v);
    return [from, to];
  }
  function insertText(s, host, text) {
    const lines = String(text).replace(/\r\n?/g, '\n').split('\n');
    lines.forEach((line, i) => {
      if (i) { insertParagraph(s, host); s = chosen(s.doc); }
      if (!line && lines.length > 1) return;
      if (line.includes('\t') && joins(s.a.n)) {
        const [, to] = type(s, host, line), t = to.n;
        // A tab keeps its width only where white space does.
        for (let k; (k = t.data.lastIndexOf('\t')) >= 0;) {
          if (k + 1 < t.data.length) part(t, k + 1);
          const tab = k ? part(t, k) : t, span = make(host, 'span');
          setAttribute.call(span, 'style', 'white-space:pre');
          put(span, tab.parentNode, tab); put(tab, span);
          if (!k) break;
        }
        S.set(s.doc, to.n, to.o, to.n, to.o);
      } else {
        const [, to] = type(s, host, line);
        S.set(s.doc, to.n, to.o, to.n, to.o);
      }
      if (i < lines.length - 1) s = chosen(s.doc);
    });
    return true;
  }
  const HEADING = /^h[1-6]$/;
  function insertParagraph(s, host) {
    const old = s.empty ? lookOf(s.doc) : null, { p } = clear(s, host);
    let a = at(p) || p;
    const block = blockOf(a.n, host), st = stateOf(s.doc), tag = tagOf(block);
    if (isCell(block) || tag === 'pre') { s.empty = true; s.a = p; return breakLine(s, host); }
    const li = closest(block, host, (n) => tagOf(n) === 'li' || isCell(n) || tagOf(n) === 'blockquote');
    const unit = tagOf(li) === 'li' ? li : block;
    const fresh = () => { const d = make(host, st.block); put(make(host, 'br'), d); return d; };
    let to;
    if (unit !== host && tagOf(unit) === 'li' && blank(unit, false)) to = leave(unit, host);
    else if (unit === host) {
      if (blank(host, false)) {
        for (const c of kids(host)) take(c);
        put(fresh(), host); to = put(fresh(), host);
      } else {
        const prev = a.prev, start = !prev || (prev.c === '\n' && !isBr(prev.n.childNodes && prev.n.childNodes[prev.o]));
        const [up, i] = top(a.n, a.o, host);
        if (start && a.next.c !== '\n') { put(fresh(), host, host.childNodes[i] || null); to = { n: a.n, o: a.o, same: true }; } else {
          if (i > 0 && isBr(host.childNodes[i - 1]) && a.next.c !== '\n') put(make(host, 'br'), host, host.childNodes[i - 1]);
          const d = make(host, st.block), rest = kids(up).slice(top(a.n, a.o, host)[1]);
          put(d, host, rest[0] || null);
          for (const c of rest) put(c, d);
          headed(d, null);
          to = d;
        }
      }
    } else {
      const last = a.next.c === '\n', right = cleave(a.n, a.o, unit);
      if (isBr(lastOf(unit)) && !blank(unit, false) && !blank(right, false)) { const b = lastOf(unit); put(make(host, 'br'), b.parentNode, b); }
      tailed(unit);
      if (last && HEADING.test(tagOf(right)) && blank(right, false)) { const d = fresh(); put(d, right.parentNode, right); take(right); to = d; } else { headed(right, block); to = right; }
    }
    if (to.same) S.set(s.doc, a.n, a.o, a.n, a.o); else {
      const q = at({ n: to.n || to, o: to.n ? to.o : 0 });
      even(q.n, q.o);
      const b = at({ n: to.n || to, o: to.n ? to.o : 0 });
      S.set(s.doc, b.n, b.o, b.n, b.o);
      if (a.n.isConnected && isText(a.n)) even(a.n, a.n.data.length);
    }
    if (old) lookNext(s.doc, old);
    return true;
  }
  const lastOf = (n) => { let k = n.lastChild; while (k && k.lastChild && !isThing(k)) k = k.lastChild; return k; };
  // A place in an element as one between its children, with what is around it parted.
  function top(n, o, host) {
    let [p, i] = between(n, o);
    while (p !== host) {
      const up = p.parentNode, at = indexOf(p);
      if (i === 0) [p, i] = [up, at]; else if (i === p.childNodes.length) [p, i] = [up, at + 1]; else { const r = cleave(p, i, p); [p, i] = [up, indexOf(r)]; }
    }
    return [p, i];
  }
  // The first half of what was parted is held open if nothing is left in it; empty elements at the cut go.
  function tailed(el) {
    if (blank(el)) { let d = el; while (isEl(d.lastChild) && !isThing(d.lastChild) && !isBr(d.lastChild)) d = d.lastChild; while (tagOf(d) === 'a' && d !== el) { const up = d.parentNode; take(d); d = up; } prop(el, d); return; }
    for (let n = lastOf(el); n && n !== el && isEl(n) && !isBr(n) && blank(n) && !isCell(n);) { const up = n.parentNode; take(n); n = up.lastChild ? null : up; }
  }
  function headed(el) {
    const line = () => { let n = el; while (n.firstChild && !isThing(n.firstChild) && isEl(n.firstChild) && !isList(n.firstChild) && !isBr(n.firstChild)) n = n.firstChild; return n; };
    for (;;) {
      const first = line();
      if (first !== el && !isBlock(first) && !first.firstChild && first.nextSibling && !isBlock(first.nextSibling) && !blank(el)) { take(first); continue; }
      let d = first;
      while (tagOf(d) === 'a' && d !== el && blank(d)) { const up = d.parentNode; take(d); d = up; }
      const next = d.firstChild;
      if (blank(el)) prop(el, d); else if (!next || isList(next)) put(make(el, 'br'), d, next);
      return;
    }
  }
  function breakLine(s, host) {
    const { p } = clear(s, host), old = s.empty ? lookOf(s.doc) : null, a = at(p) || p;
    const own = a.next, ends = own.c === '\n', br = ends && own.n.nodeType !== 3 ? own.n.childNodes[own.o] : null;
    if (!joins(a.n) && !closest(a.n, null, (n) => tagOf(n) === 'pre')) {
      const more = ends && !isBr(br) && !isText(own.n);
      const [, to] = typed(a, host, more ? '\n\n' : '\n');
      if (more) to.o--;
      S.set(s.doc, to.n, to.o, to.n, to.o);
      return true;
    }
    const [up, i] = between(a.n, a.o), one = put(make(host, 'br'), up, up.childNodes[i] || null);
    if (ends && !isBr(br)) put(make(host, 'br'), up, one.nextSibling);
    const next = one.nextSibling;
    if (isText(next)) { even(next, 0); S.set(s.doc, next, 0, next, 0); } else { const q = { n: up, o: indexOf(one) + 1 }, b = at(q) || q; S.set(s.doc, b.n, b.o, b.n, b.o); }
    if (old) lookNext(s.doc, old);
    return true;
  }
  function typed(a, host, text) {
    let { n, o } = a;
    if (!isText(n)) { const t = host.ownerDocument.createTextNode(''); put(t, n, n.childNodes[o] || null); [n, o] = [t, 0]; }
    write(n, o, 0, text);
    return [point(n, o), point(n, o + text.length)];
  }

  // ---------------------------------------------------------------- lists
  // Part a list around some of its items, which then are all there is in it.
  function apart(list, items) {
    const rest = kids(list), i = rest.indexOf(items[items.length - 1]), k = rest.indexOf(items[0]);
    if (rest.slice(i + 1).some((n) => !blank(n) || isEl(n))) { const r = cloneNode.call(list, false); put(r, list.parentNode, list.nextSibling); for (const c of rest.slice(i + 1)) put(c, r); }
    if (rest.slice(0, k).some((n) => !blank(n) || isEl(n))) { const l = cloneNode.call(list, false); put(l, list.parentNode, list); for (const c of rest.slice(0, k)) put(c, l); }
  }
  // An empty item leaves its list: for the list around it, or for a paragraph.
  function leave(li, host) {
    const list = li.parentNode, outer = list.parentNode;
    if (isList(outer) || tagOf(outer) === 'li') { const r = raise(li, host); return { n: r, o: 0 }; }
    apart(list, [li]);
    const d = make(host, stateOf(host.ownerDocument).block);
    put(d, outer, list);
    for (const c of kids(li)) put(c, d);
    prop(d);
    take(list);
    return { n: d, o: 0 };
  }
  // An item goes one list out.
  function raise(li) {
    const list = li.parentNode, outer = list.parentNode;
    if (isList(outer)) { apart(list, [li]); put(li, outer, list); take(list); return li; }
    if (tagOf(outer) === 'li') {
      const rest = kids(list).slice(indexOf(li) + 1).filter((n) => isEl(n));
      put(li, outer.parentNode, outer.nextSibling);
      if (rest.length) { const sub = cloneNode.call(list, false); put(sub, li); for (const c of rest) put(c, sub); }
      // What came after the list in the item around it goes along.
      if (kids(list).every((n) => !isEl(n))) take(list);
      return li;
    }
    return null;
  }
  // An item becomes lines of what its list is in.
  function unlist(li) {
    const list = li.parentNode;
    if (raise(li)) return;
    apart(list, [li]);
    const up = list.parentNode, all = kids(li);
    for (const c of all) put(c, up, list);
    const ends = all.filter((n) => !blank(n)), last = ends[ends.length - 1];
    take(list);
    let next = last ? last.nextSibling : null;
    while (next && isText(next) && blank(next)) next = next.nextSibling;
    if (last && !isBlock(last) && !isBr(last) && next) put(make(up, 'br'), up, last.nextSibling);
    const prev = all[0] && all[0].previousSibling;
    if (prev && !isBlock(prev) && !isBr(prev) && !isBlock(all[0])) put(make(up, 'br'), up, all[0]);
  }
  function listed(s, host, tag) {
    const units = lines(s, host), items = units.map((u) => closest(u.block, host, (n) => tagOf(n) === 'li' && isList(n.parentNode)));
    if (items.every((li) => li)) {
      const own = [...new Set(items)];
      if (own.every((li) => tagOf(li.parentNode) === tag)) { for (const li of own) unlist(li); return; }
      for (const list of new Set(own.map((li) => li.parentNode))) if (tagOf(list) !== tag) { apart(list, own.filter((li) => li.parentNode === list)); meld(rename(list, tag, true)); }
      return;
    }
    let list = null;
    units.forEach((u, i) => {
      if (items[i]) {
        const old = items[i].parentNode;
        if (list && old !== list && old.parentNode === list.parentNode) { for (const c of kids(old)) put(c, list); take(old); } else if (old !== list) list = tagOf(old) === tag ? old : rename(old, tag, true);
        return;
      }
      const li = make(host, 'li'), whole = u.whole && u.block !== host && /^(p|div)$/.test(tagOf(u.block));
      const keep = u.whole && u.block !== host && !isCell(u.block) && !whole ? u.block : null;
      const place = whole || keep ? u.block : u.nodes[0] || null, up = whole || keep ? u.block.parentNode : u.block;
      if (!list || list.parentNode !== up || !near(list, place)) { list = make(host, tag); put(list, up, place); }
      put(li, list);
      if (keep) put(keep, li); else for (const n of u.nodes) put(n, li);
      if (u.br && u.br.isConnected && !li.contains(u.br)) take(u.br);
      if (whole) take(u.block);
      prop(li);
    });
    if (list) meld(list);
  }
  const near = (a, b) => { let n = a.nextSibling; while (n && n !== b && isText(n) && blank(n)) n = n.nextSibling; return n === b || b === null; };
  // Lists of a kind that come to stand side by side are one.
  function meld(list) {
    const beside = (n, way) => { do n = n[way]; while (n && isText(n) && blank(n)); return n && tagOf(n) === tagOf(list) ? n : null; };
    const prev = beside(list, 'previousSibling'), next = beside(list, 'nextSibling');
    if (prev) { const first = list.firstChild; for (const c of kids(prev)) put(c, list, first); take(prev); }
    if (next) { for (const c of kids(next)) put(c, list); take(next); }
  }

  // ---------------------------------------------------------------- lines and blocks
  // The lines that are selected: the block each is in, its nodes, and whether that is all of the block.
  function lines(s, host) {
    const a = at(s.a), z = at(s.z), out = [];
    let p = go(a, true, 'paragraphboundary'), stop = at(go(z, false, 'paragraphboundary')).i;
    // A selection that ends where a line starts has nothing of that line.
    if (!s.empty && z.i > a.i && z.prev && z.prev.c === '\n') stop = z.i - 1;
    for (let q = at(p); q; q = at(p)) {
      const block = blockOf(q.n, host);
      const first = q.n === block ? block.childNodes[q.o] || null : childOf(block, q.n);
      let from = first;
      while (from && from.previousSibling && !isBr(from.previousSibling) && !isBlock(from.previousSibling)) from = from.previousSibling;
      const [nodes, br] = from ? lineFrom(from) : [[], null];
      if (!nodes.length && br) nodes.push(br);
      const rest = kids(block).filter((n) => !nodes.includes(n) && n !== br && !blank(n));
      if (!out.some((u) => u.block === block && u.nodes[0] === nodes[0])) out.push({ block, nodes, br: nodes.includes(br) ? null : br, whole: !rest.length });
      const end = go(q, false, 'paragraphboundary'), e = at(end);
      if (!e || e.i >= stop || e.i >= e.last) break;
      p = go(e, false, 'character');
    }
    return out;
  }
  const FORMATS = /^(address|article|aside|blockquote|dd|div|dl|dt|footer|h[1-6]|header|main|nav|p|pre|section|hgroup|figure|figcaption|details|summary)$/;
  const SWAPPED = /^(address|div|h[1-6]|p|pre)$/;
  function formatBlock(s, host, tag) {
    let el = null, up = null;
    for (const u of lines(s, host)) {
      const swap = u.whole && u.block !== host && SWAPPED.test(tagOf(u.block)), parent = swap ? u.block.parentNode : u.block;
      const before = swap ? u.block : u.nodes[0] || null;
      if (!el || up !== parent || !near(el, before)) { el = make(host, tag); up = parent; put(el, parent, before); } else if (el.firstChild && !isBr(lastOf(el))) put(make(host, 'br'), el);
      for (const n of u.nodes) put(n, el);
      if (u.br) take(u.br);
      if (swap) take(u.block);
      prop(el);
      if (!u.nodes.length && s.empty) for (const p of [s.a, s.z]) { p.n = el; p.o = 0; }
    }
  }
  // The side that text in an element is on.
  function sided(el) {
    const { textAlign: v, direction } = style(el), rtl = direction === 'rtl';
    return v === 'start' || v === '-webkit-auto' ? (rtl ? 'right' : 'left') : v === 'end' ? (rtl ? 'left' : 'right') : v;
  }
  function justify(s, host, how) {
    for (const u of lines(s, host)) {
      let el = u.block;
      if (!el.style.textAlign && sided(el) === how) continue;
      if (!u.whole || el === host) { el = make(host, 'div'); put(el, u.block, u.nodes[0] || null); for (const n of u.nodes) put(n, el); if (u.br) take(u.br); }
      restyle(el, 'text-align', how);
    }
  }
  function restyle(el, k, v) {
    const c = cloneNode.call(el, false);
    if (v === null) { c.style.removeProperty(k); if (k === 'text-decoration-line') c.style.removeProperty('text-decoration'); } else c.style.setProperty(k, v);
    const now = c.getAttribute('style');
    say(el, 'style', now || null);
  }
  const INDENTED = 'margin: 0 0 0 40px; border: none; padding: 0px;';
  function indent(s, host) {
    let box = null;
    const done = new Set();
    for (const u of lines(s, host)) {
      const li = closest(u.block, host, (n) => tagOf(n) === 'li' && isList(n.parentNode));
      if (li) {
        if (done.has(li)) continue;
        done.add(li);
        const list = li.parentNode;
        let prev = li.previousSibling, next = li.nextSibling;
        while (prev && !isEl(prev)) prev = prev.previousSibling;
        while (next && !isEl(next)) next = next.nextSibling;
        if (isList(prev) && tagOf(prev) === tagOf(list)) put(li, prev); else if (isList(next) && tagOf(next) === tagOf(list)) put(li, next, next.firstChild); else { const sub = make(host, tagOf(list)); put(sub, list, li); put(li, sub); }
        continue;
      }
      const whole = u.whole && u.block !== host && !isCell(u.block), parent = whole ? u.block.parentNode : u.block, before = whole ? u.block : u.nodes[0] || null;
      if (!box || box.parentNode !== parent || !near(box, before)) { box = make(host, 'blockquote'); setAttribute.call(box, 'style', INDENTED); put(box, parent, before); }
      if (whole) put(u.block, box); else { for (const n of u.nodes) put(n, box); if (u.br) { if (isBlock(u.br.nextSibling) || !u.br.nextSibling || !box.nextSibling) take(u.br); else take(u.br); } }
    }
  }
  function outdent(s, host) {
    const done = new Set();
    for (const u of lines(s, host)) {
      const el = closest(u.block, host, (n) => (tagOf(n) === 'li' && isList(n.parentNode)) || tagOf(n) === 'blockquote');
      if (!el || done.has(el)) continue;
      if (tagOf(el) === 'li') { done.add(el); unlist(el); continue; }
      const nodes = u.block === el ? u.nodes.concat(u.br || []) : [childOf(el, u.block)], rest = kids(el);
      const i = rest.indexOf(nodes[0]), z = rest.indexOf(nodes[nodes.length - 1]);
      const after = rest.slice(z + 1), up = el.parentNode;
      if (after.some((n) => !blank(n))) { const r = cloneNode.call(el, false); put(r, up, el.nextSibling); for (const c of after) put(c, r); }
      for (const n of nodes) put(n, up, el.nextSibling && nodes[0] !== n ? nodes[nodes.indexOf(n) - 1].nextSibling : el.nextSibling);
      if (!rest.slice(0, i).some((n) => !blank(n))) take(el);
    }
  }

  // ---------------------------------------------------------------- how text looks
  const line = (what) => (el) => { const s = el.style; return (s.textDecorationLine || s.textDecoration || '').includes(what); };
  const SIZES = ['x-small', 'small', 'medium', 'large', 'x-large', 'xx-large', 'xxx-large'], PIXELS = [10, 13, 16, 18, 24, 32, 48];
  // A kind of looks: the element for it, those that count as it, the property, and its value.
  const LOOKS = {
    bold: { tag: 'b', tags: /^(b|strong)$/, css: 'font-weight', on: 'bold', off: 'normal', is: (v) => v === 'bold' || +v >= 600 },
    italic: { tag: 'i', tags: /^(i|em)$/, css: 'font-style', on: 'italic', off: 'normal', is: (v) => /italic|oblique/.test(v) },
    underline: { tag: 'u', tags: /^u$/, css: 'text-decoration-line', on: 'underline', deco: true, has: line('underline') },
    strikethrough: { tag: 'strike', tags: /^(s|strike|del)$/, css: 'text-decoration-line', on: 'line-through', deco: true, has: line('line-through') },
    subscript: { tag: 'sub', tags: /^su[bp]$/, css: 'vertical-align', on: 'sub', align: true },
    superscript: { tag: 'sup', tags: /^su[bp]$/, css: 'vertical-align', on: 'super', align: true },
    forecolor: { attr: 'color', css: 'color' },
    backcolor: { css: 'background-color' },
    hilitecolor: { css: 'background-color' },
    fontname: { attr: 'face', css: 'font-family' },
    fontsize: { attr: 'size', css: 'font-size' },
  };
  const carries = (el, k) => { const l = LOOKS[k]; return isEl(el) && ((l.tags && l.tags.test(el.localName)) || (l.attr && el.localName === 'font' && attr(el, l.attr) !== null) || (l.has ? l.has(el) : el.style.getPropertyValue(l.css) !== '')); };
  // Does a text look so?
  function isOn(n, k) {
    const l = LOOKS[k], el = isText(n) ? n.parentNode : n;
    if (l.is) return l.is(style(el).getPropertyValue(l.css));
    for (let e = el; isEl(e); e = e.parentNode) {
      const v = style(e).getPropertyValue(l.css);
      if (l.deco ? v.includes(l.on) : v === l.on) return true;
      if (isBlock(e) && l.align) break;
    }
    return false;
  }
  // The texts that are selected, parted at the ends.
  function texts(s, host) {
    const a = at(s.a), z = at(s.z), out = [];
    if (!a || !z || a.i >= z.i) return out;
    const from = a.next.mark ? a : { n: a.next.n, o: a.next.o };
    if (isText(from.n) && from.o < from.n.data.length) { s.a.n = from.n; s.a.o = from.o; if (from.o > 0) { const r = part(from.n, from.o); s.a.n = r; s.a.o = 0; } }
    const e = at(s.z);
    if (isText(e.n) && e.o > 0) { s.z.n = e.n; s.z.o = e.o; if (e.o < e.n.data.length) part(e.n, e.o); }
    const walk = (n) => {
      for (const c of kids(n)) {
        const i = indexOf(c);
        if (cmpPoints(n, i + 1, s.a.n, s.a.o) <= 0 || cmpPoints(n, i, s.z.n, s.z.o) >= 0) continue;
        if (isText(c)) { if (c.data && !(blank(c) && (isBlock(c.previousSibling) || isBlock(c.nextSibling) || isList(n) || /^(table|tbody|tr)$/.test(tagOf(n))))) { if (cmpPoints(c, 0, s.z.n, s.z.o) < 0 && cmpPoints(c, c.data.length, s.a.n, s.a.o) > 0) out.push(c); } } else if (!isThing(c)) walk(c);
      }
    };
    walk(host);
    return out;
  }
  // Part an element so that of its texts only those wanted are in it. Answers it.
  function single(el, wanted) {
    const own = wanted.filter((t) => el.contains(t)), first = own[0], last = own[own.length - 1];
    const edge = (n, way) => { for (; n !== el; n = n.parentNode) if (n[way]) return false; return true; };
    if (!edge(last, 'nextSibling')) { const r = cleave(last, last.data.length, el); clean(r); }
    if (!edge(first, 'previousSibling')) { const r = cleave(first, 0, el); clean(el); el = r; }
    return el;
  }
  const clean = (el) => { for (const e of Array.from(el.querySelectorAll('*')).reverse()) if (!e.firstChild && !isThing(e) && !isBr(e) && !isBlock(e)) take(e); if (!el.firstChild) take(el); };
  // Take a kind of looks off the texts.
  function strip(all, host, test, off) {
    for (const t of all) for (let e = t.parentNode; e && e !== host && !isBlock(e);) {
      const up = e.parentNode;
      if (test(e)) { off(single(e, all)); e = t.parentNode; while (e && e !== up && e !== host && !isBlock(e) && !test(e)) e = e.parentNode; continue; }
      e = up;
    }
  }
  function off(el, k) {
    const l = LOOKS[k];
    if (l.tags && l.tags.test(el.localName)) { const left = Array.from(el.attributes).filter((a) => !(a.name === 'style' && !a.value)); if (!left.length) { unwrap(el); return; } el = rename(el, 'span', true); }
    if (l.attr && el.localName === 'font') say(el, l.attr, null);
    if (l.has ? l.has(el) : el.style.getPropertyValue(l.css)) restyle(el, l.css, null);
    bare(el);
  }
  const bare = (el) => { if (/^(span|font)$/.test(el.localName) && !el.attributes.length) unwrap(el); };
  // The selected texts as runs of neighbours that can be held by one element each.
  function runs(all) {
    const out = [], set = new Set(all), seen = new Set();
    const full = (n) => (isText(n) ? set.has(n) || n.data === '' : isBr(n) || isThing(n) ? !isBlock(n) : isEl(n) && !isBlock(n) && !!n.firstChild && kids(n).every(full));
    all.forEach((t, i) => {
      if (seen.has(t)) return;
      let n = t;
      // Only the first stays within the elements that it is all of.
      if (i) while (n.parentNode && !isBlock(n.parentNode) && full(n.parentNode)) n = n.parentNode;
      const run = [n];
      for (let m = n.nextSibling; m && full(m); m = m.nextSibling) run.push(m);
      while (run.length > 1 && (isBr(run[run.length - 1]) || isThing(run[run.length - 1]))) run.pop();
      for (const r of run) for (const x of all) if (r.contains(x)) seen.add(x);
      out.push(run);
    });
    return out;
  }
  const around = (run, el) => { put(el, run[0].parentNode, run[0]); for (const n of run) put(n, el); return el; };
  const alone = (run) => { const p = run[0].parentNode; return p.firstChild === run[0] && p.lastChild === run[run.length - 1] ? p : null; };
  const twins = (a, b) => isEl(a) && isEl(b) && a.localName === b.localName && a.attributes.length === b.attributes.length && Array.from(a.attributes).every((x) => attr(b, x.name) === x.value);
  function fuse(el) {
    for (const way of ['previousSibling', 'nextSibling']) {
      const o = el[way];
      if (!twins(el, o)) continue;
      const ref = way === 'nextSibling' ? null : el.firstChild;
      for (const c of kids(o)) put(c, el, ref);
      take(o);
    }
  }
  // Give what is selected a look, or with null take it off.
  function paint(s, host, k, v) {
    const l = LOOKS[k], css = stateOf(s.doc).css, all = texts(s, host);
    if (!all.length) return false;
    // What says that it is not to look so goes first.
    if (v !== null && l.off) strip(all, host, (e) => { const said = e.style.getPropertyValue(l.css); return said !== '' && !l.is(said); }, (e) => off(e, k));
    if (v !== null && l.tags) { if (!l.align) { const rest = all.filter((t) => !isOn(t, k)); if (!rest.length) return true; return lay(rest, k, v, css, host); } }
    strip(all, host, (e) => carries(e, k), (e) => off(e, k));
    if (v === null) {
      // What the block it stands in says is said against.
      const still = l.off ? all.filter((t) => isOn(t, k)) : [];
      for (const run of still.length ? runs(still) : []) { const el = make(host, 'span'); el.style.setProperty(l.css, l.off); around(run, el); }
      return true;
    }
    return lay(all, k, v, css, host);
  }
  function lay(all, k, v, css, host) {
    const l = LOOKS[k];
    for (const run of runs(all)) {
      const inside = all.filter((t) => run.some((r) => r !== t && r.contains(t)));
      if (inside.length) for (const r of run) if (isEl(r)) for (const e of [...r.querySelectorAll('*'), r].reverse()) if (e.isConnected && carries(e, k) && run.indexOf(e) < 0) off(e, k);
      const only = alone(run);
      if (!css && l.attr) {
        if (tagOf(only) === 'font' && only !== host) { say(only, l.attr, v[0]); continue; }
        const el = make(host, 'font'); setAttribute.call(el, l.attr, v[0]); fuse(around(run, el));
      } else if (!css && l.tag) {
        // Those of a kind within it are of no more use.
        const own = run.flatMap((r) => (isEl(r) && l.tags.test(r.localName) && !r.attributes.length ? unwrap(r) : [r]));
        fuse(around(own, make(host, l.tag)));
      } else {
        const value = l.attr ? v[1] : l.on || v[1];
        if (k === 'hilitecolor' || k === 'backcolor') if (/^(transparent|rgba\(0, 0, 0, 0\))$/.test(value)) continue;
        if (tagOf(only) === 'span' && only !== host) { restyle(only, l.css, l.deco ? [only.style.textDecorationLine, value].filter((x) => x && x !== 'none').join(' ') : value); continue; }
        const el = make(host, 'span'); el.style.setProperty(l.css, value); fuse(around(run, el));
      }
    }
    return true;
  }
  const PLAIN = /^(acronym|b|bdo|big|cite|code|dfn|em|font|i|ins|kbd|nobr|q|s|samp|small|strike|strong|sub|sup|tt|u|var)$/;
  function removeFormat(s, host) {
    const all = texts(s, host);
    strip(all, host, (e) => PLAIN.test(e.localName) || (e.localName === 'span' && attr(e, 'style') !== null), (e) => { if (e.localName === 'span' && e.attributes.length > 1) say(e, 'style', null); else unwrap(e); });
  }
  const isLink = (e) => tagOf(e) === 'a';
  function createLink(s, host, url) {
    let all;
    if (s.empty) { const [a, z] = type(s, host, url); s.a = Object.assign(a, { later: true }); s.z = z; s.empty = false; }
    all = texts(s, host);
    strip(all, host, isLink, unwrap);
    for (const run of runs(all)) { const el = make(host, 'a'); setAttribute.call(el, 'href', url); around(run, el); }
  }

  // ---------------------------------------------------------------- markup
  const SOFT = /^(p|div|address|section|article)$/;
  function insertNodes(s, host, frag) {
    const { p } = clear(s, host);
    let a = at(p) || p;
    let nodes = kids(frag);
    if (!nodes.length) { stand(s, a.n, a.o); return; }
    // Within a document it is known what stands on lines of its own; until then the names must do.
    const LINES = /^(address|article|aside|blockquote|center|details|dd|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|h[1-6]|header|hr|li|main|menu|nav|ol|p|pre|section|table|ul)$/;
    const isLine = (n) => LINES.test(tagOf(n));
    if (nodes.some(isLine)) nodes = nodes.filter((n) => !isText(n) || /[^ \t\r\n]/.test(n.data));
    const block = blockOf(a.n, host), br = a.next ? holder(a) : null, li = closest(a.n, host, (n) => tagOf(n) === 'li' || isCell(n));
    const flat = nodes.length === 1 && SOFT.test(tagOf(nodes[0])) && !(block === host && blank(host, false)) && !kids(nodes[0]).some(isLine);
    if (flat) nodes = kids(nodes[0]);
    const last = nodes[nodes.length - 1];
    const finish = (n) => {
      if (!n || !n.isConnected) { stand(s, a.n, a.o); return; }
      let d = n;
      while (d.lastChild && !isThing(d)) d = d.lastChild;
      const e = isText(d) ? point(d, d.data.length) : point(d.parentNode, indexOf(d) + 1);
      for (const t of nodes) { const f = isText(t) ? t : t.firstChild; if (f && isText(f) && f.isConnected && (t === nodes[0] || t === last)) even(f, t === nodes[0] ? 0 : f.data.length); }
      const b = isText(e.n) ? e : at(e) || e;
      S.set(s.doc, b.n, b.o, b.n, b.o);
    };
    if (!nodes.some(isLine)) {
      // What is put in looks as it does by itself: elements that only give looks are parted for it.
      let el = null;
      for (let n = isText(a.n) ? a.n.parentNode : a.n; n !== block; n = n.parentNode) if (/^(b|strong|i|em|u|s|strike|font|sub|sup|span|code|small|big)$/.test(n.localName)) el = n;
      let up, i;
      if (el) { const r = cleave(a.n, a.o, el); up = r.parentNode; i = indexOf(r); if (blank(r)) take(r); if (blank(el)) { i--; take(el); } } else [up, i] = between(a.n, a.o);
      const ref = up.childNodes[i] || null;
      for (const n of nodes) put(n, up, ref);
      if (br && br.isConnected) take(br);
      finish(last);
      return;
    }
    if (tagOf(li) === 'li' && nodes.length === 1 && isList(nodes[0])) {
      const items = kids(nodes[0]).filter(isEl), right = cleave(a.n, a.o, li);
      for (const n of items) put(n, li.parentNode, right);
      if (blank(li, false)) take(li); else tailed(li);
      if (blank(right, false)) take(right); else headed(right);
      nodes = items;
      finish(items[items.length - 1]);
      return;
    }
    const inner = (n) => (isLine(n) ? kids(n) : [n]);
    const soft = (n) => !isLine(n) || (SOFT.test(tagOf(n)) && !kids(n).some(isLine));
    const open = block === host || isCell(block) || tagOf(block) === 'li' || tagOf(block) === 'blockquote';
    if (open) {
      // Here the blocks go straight in, between what is before and after on the line.
      const empty = blank(block, false);
      const [up, i] = top(a.n, a.o, block), ref = up.childNodes[i] || null;
      let list = nodes.slice();
      if (!empty && a.prev && a.prev.c !== '\n' && soft(list[0])) list.splice(0, 1, ...inner(list[0]));
      for (const n of list) put(n, up, ref);
      if (br && br.isConnected) take(br);
      const end = list[list.length - 1];
      if (isLine(end) && soft(end) && ref && ref.isConnected && !isBlock(ref)) { const [more, stop] = lineFrom(ref), e = point(end, nodeLen(end)); for (const n of more) put(n, end); if (stop) take(stop); const q = at(e); S.set(s.doc, q.n, q.o, q.n, q.o); return; }
      finish(end);
      return;
    }
    const right = cleave(a.n, a.o, block), list = nodes.slice();
    let end = last;
    if (!blank(block, false) && soft(list[0])) { const f = list.shift(); for (const n of inner(f)) put(n, block); }
    let after = null;
    if (list.length && !blank(right, false) && soft(list[list.length - 1])) { const f = list.pop(), ins = inner(f), ref = right.firstChild; for (const n of ins) put(n, right, ref); end = ins[ins.length - 1] || right; after = ins; }
    for (const n of list) { if (isLine(n)) put(n, right.parentNode, right); else { let b = right.previousSibling; if (b === block || !b.made) { b = cloneNode.call(block, false); b.made = true; put(b, right.parentNode, right); } put(n, b); } }
    if (blank(block, false)) take(block); else tailed(block);
    if (blank(right, false)) take(right); else if (!after) headed(right);
    finish(end);
  }
  const parse = (host, html) => { const t = make(host, 'template'); t.innerHTML = html; return t.content; };

  // ---------------------------------------------------------------- commands
  const colour = (v) => { const el = g.document.createElement('i'); el.style.color = v; const said = el.style.color; if (!said) return null; const c = S.colourOf(said); return c === null ? null : [c, said]; };
  const size = (v, now) => {
    const m = /^\s*([+-]?)(\d+)/.exec(v);
    if (!m) return null;
    const n = Math.max(1, Math.min(7, m[1] ? 3 + (m[1] === '-' ? -m[2] : +m[2]) : +m[2]));
    return [String(n), SIZES[n - 1]];
  };
  const values = { forecolor: colour, backcolor: colour, hilitecolor: colour, fontname: (v) => (v ? [v, v] : null), fontsize: size };
  // What is done to what is selected, which then stays so.
  const keeping = (f) => (s, host, v) => { const r = f(s, host, v); if (r !== false) choose(s); return r !== false; };
  const look = (k) => (s, host, v) => {
    const l = LOOKS[k];
    let to;
    if (values[k]) { to = values[k](v); if (to === null) return k === 'fontsize' ? false : null; } else to = state(s.doc, k) ? null : true;
    if (s.empty) { const now = lookOf(s.doc) || { props: new Map(), chain: [] }; if (l.align) { now.props.delete('subscript'); now.props.delete('superscript'); } if (to !== null && !values[k] && isOn(s.a.n, k)) now.props.delete(k); else if (to === null && !isOn(s.a.n, k)) now.props.delete(k); else now.props.set(k, to); lookNext(s.doc, now); return null; }
    paint(s, host, k, to);
    choose(s);
    return true;
  };
  // Kind of typing, what the event is called, whether it is for rich text alone, and what it does.
  const COMMANDS = {
    inserttext: ['type', 'insertText', false, (s, h, v) => insertText(s, h, v)],
    insertparagraph: ['type', 'insertParagraph', false, insertParagraph],
    insertlinebreak: ['type', 'insertLineBreak', false, breakLine],
    delete: ['back', 'deleteContentBackward', false, (s, h) => remove(s, h, true, 'character')],
    forwarddelete: ['on', 'deleteContentForward', false, (s, h) => remove(s, h, false, 'character')],
    inserthtml: ['', '', false, (s, h, v) => { if (modeOf(h) === 'plain') { const d = parse(h, v); return insertText(s, h, d.textContent); } insertNodes(s, h, parse(h, v)); return true; }],
    createlink: ['', 'insertLink', true, (s, h, v) => { if (!v) return false; createLink(s, h, v); choose(s); return true; }],
    unlink: ['', '', true, keeping((s, h) => { if (s.empty) return false; strip(texts(s, h), h, isLink, unwrap); return true; })],
    removeformat: ['', 'formatRemove', true, keeping((s, h) => { if (s.empty) return false; removeFormat(s, h); return true; })],
    formatblock: ['', '', true, keeping((s, h, v) => { const tag = String(v).replace(/^<|>$/g, '').toLowerCase(); if (!FORMATS.test(tag)) return false; formatBlock(s, h, tag); return true; })],
    indent: ['', 'formatIndent', true, keeping(indent)],
    outdent: ['', 'formatOutdent', true, keeping(outdent)],
    insertunorderedlist: ['', 'insertUnorderedList', true, keeping((s, h) => listed(s, h, 'ul'))],
    insertorderedlist: ['', 'insertOrderedList', true, keeping((s, h) => listed(s, h, 'ol'))],
    inserthorizontalrule: ['', '', true, (s, h, v) => { const d = parse(h, '<hr>'); if (v) d.firstChild.id = v; insertNodes(s, h, d); return true; }],
    insertimage: ['', '', true, (s, h, v) => { const d = parse(h, '<img>'); if (v) d.firstChild.setAttribute('src', v); insertNodes(s, h, d); return true; }],
  };
  for (const [k, to] of [['Center', 'center'], ['Left', 'left'], ['Right', 'right'], ['Full', 'justify']]) COMMANDS['justify' + k.toLowerCase()] = ['', 'formatJustify' + k, true, keeping((s, h) => justify(s, h, to))];
  for (const [k, name] of [['bold', 'formatBold'], ['italic', 'formatItalic'], ['underline', 'formatUnderline'], ['strikethrough', 'formatStrikeThrough'], ['subscript', 'formatSubscript'], ['superscript', 'formatSuperscript'], ['forecolor', ''], ['backcolor', ''], ['hilitecolor', ''], ['fontname', ''], ['fontsize', '']]) COMMANDS[k] = ['', name, true, look(k)];
  // What is only asked for by what the user does.
  const USER = {
    insertText: ['type', COMMANDS.inserttext[3]], insertParagraph: ['type', insertParagraph], insertLineBreak: ['type', breakLine],
    deleteContentBackward: ['back', COMMANDS.delete[3]], deleteContentForward: ['on', COMMANDS.forwarddelete[3]],
    deleteByCut: ['', COMMANDS.delete[3]],
    formatBold: ['', look('bold')], formatItalic: ['', look('italic')], formatUnderline: ['', look('underline')],
    insertReplacementText: ['', (s, h, v) => insertText(s, h, v)],
  };
  const BY = { Word: 'word', SoftLine: 'lineboundary', HardLine: 'paragraphboundary' };
  for (const k in BY) for (const back of [true, false]) USER['delete' + k + (back ? 'Backward' : 'Forward')] = ['', (s, h) => remove(s, h, back, BY[k])];

  const tell = (host, type, init) => { const e = new InputEvent(type, Object.assign({ bubbles: true, cancelable: type === 'beforeinput', composed: true, view: g }, init)); e.isTrusted = true; return e; };
  const heard = (host, inputType, data = null, dataTransfer = null) => { if (host.isConnected) dispatch(host, tell(host, 'input', { inputType, data, dataTransfer })); };

  // ---------------------------------------------------------------- what the page asks
  function state(doc, k) {
    const now = lookOf(doc);
    if (now && now.props.has(k)) return now.props.get(k) !== null;
    if (now && LOOKS[k].tags && now.chain.some((e) => carries(e, k))) return true;
    return every(doc, (n) => isOn(n, k)) === true;
  }
  // Whether something is so of all that is selected, of none of it, or only of some: null.
  function every(doc, test) {
    const p = S.get(doc);
    if (!p) return false;
    const s = plain(doc);
    if (s.empty) return !!test((at(s.a) || s.a).n);
    const all = seen(s, hostOf(p[0]) || doc.documentElement).map((t) => !!test(t));
    return !all.length ? false : all.every((x) => x === all[0]) ? all[0] : null;
  }
  const plain = (doc) => { const was = held, s = chosen(doc); held = was; return s; };
  // The same as `texts`, with nothing parted.
  function seen(s, host) {
    const out = [], walk = (n) => { for (const c of kids(n)) if (isText(c)) { if (!blank(c) && cmpPoints(c, c.data.length, s.a.n, s.a.o) > 0 && cmpPoints(c, 0, s.z.n, s.z.o) < 0) out.push(c); } else walk(c); };
    walk(host);
    return out;
  }
  const hostFor = (doc) => { const p = S.get(doc); return p && hostOf(p[0]) && hostOf(p[0]) === hostOf(p[2]) ? hostOf(p[0]) : null; };
  const blockNow = (doc, host, test) => { const p = S.get(doc); return closest(isText(p[0]) ? p[0].parentNode : p[0], host, test); };
  // What an input method is putting together: in which text, from where to where, and how it reads there.
  let now = null;
  const holds = () => now !== null && now.host.isConnected && now.node.isConnected && hostOf(now.node) === now.host && now.node.data.slice(now.from, now.to) === now.went;
  const letGo = () => { if (now) now.entry.kind = ''; now = null; N.edComposing(null); };
  const editor = I.editor = {
    names: [...Object.keys(COMMANDS), 'undo', 'redo', 'stylewithcss', 'defaultparagraphseparator', 'usecss', 'justifynone'],
    enabled(doc, k) {
      const f = activeField(doc), st = stateOf(doc);
      if (f) return k === 'undo' || k === 'redo' ? N.edFieldPast(f[ID], k === 'redo') : /^(inserttext|delete|forwarddelete)$/.test(k) && !f.readOnly && !f.disabled;
      const host = hostFor(doc), s = host && plain(doc);
      if (!host) return false;
      if (k === 'undo' || k === 'redo') return past(doc, k);
      const c = COMMANDS[k];
      if (c && c[2] && modeOf(host) !== 'rich') return false;
      if (k === 'unlink' || k === 'removeformat') return !s.empty;
      return true;
    },
    state(doc, k) {
      if (k === 'stylewithcss') return stateOf(doc).css;
      if (!this.enabled(doc, k)) return false;
      const host = hostFor(doc);
      if (LOOKS[k] && LOOKS[k].tags) return state(doc, k);
      if (k === 'insertunorderedlist' || k === 'insertorderedlist') return tagOf(blockNow(doc, host, isList)) === (k[6] === 'u' ? 'ul' : 'ol');
      if (/^justify/.test(k)) return this.value(doc, k) === k.slice(7).replace('full', 'justify');
      return false;
    },
    mixed(doc, k) { return !!LOOKS[k] && !!LOOKS[k].tags && this.enabled(doc, k) && !lookOf(doc) && every(doc, (n) => isOn(n, k)) === null; },
    value(doc, k) {
      if (k === 'defaultparagraphseparator') return stateOf(doc).block;
      if (!this.enabled(doc, k)) return LOOKS[k] && LOOKS[k].tags ? 'false' : '';
      const host = hostFor(doc), s = plain(doc), a = s.empty ? at(s.a) : at(s.a), n = (!s.empty && a.next && isText(a.next.n) ? a.next : a).n, el = isText(n) ? n.parentNode : n;
      const now = lookOf(doc);
      if (/^(bold|italic|underline|strikethrough|subscript|superscript|insertunorderedlist|insertorderedlist)$/.test(k)) return String(this.state(doc, k));
      if (/^justify/.test(k)) return sided(el);
      if (k === 'formatblock') { const b = blockNow(doc, host, (e) => FORMATS.test(tagOf(e)) && e !== host); return b ? tagOf(b) : ''; }
      if (k === 'hilitecolor') return '';
      if (values[k] && now && now.props.has(k)) return k === 'fontsize' ? now.props.get(k)[0] : now.props.get(k)[1];
      if (k === 'forecolor') return style(el).color;
      if (k === 'backcolor') { for (let e = el; isEl(e); e = e.parentNode) { const c = style(e).backgroundColor; if (c !== 'rgba(0, 0, 0, 0)' && c !== 'transparent') return c; } return 'rgba(0, 0, 0, 0)'; }
      if (k === 'fontname') return style(el).fontFamily.replace(/^"([^",]*)"$/, '$1');
      if (k === 'fontsize') { const px = parseFloat(style(el).fontSize); let best = 0; PIXELS.forEach((v, i) => { if (Math.abs(v - px) < Math.abs(PIXELS[best] - px)) best = i; }); return String(best + 1); }
      return '';
    },
    run(doc, k, v) {
      const text = v === undefined || v === null ? '' : String(v), st = stateOf(doc);
      if (k === 'stylewithcss') { st.css = !/^false$/i.test(text); return true; }
      if (k === 'usecss') { st.css = /^false$/i.test(text); return true; }
      if (k === 'defaultparagraphseparator') { if (/^(div|p)$/i.test(text)) { st.block = text.toLowerCase(); return true; } return false; }
      if (!this.enabled(doc, k)) return false;
      const f = activeField(doc);
      if (f) return field(f, k, text);
      if (k === 'undo' || k === 'redo') { const host = turn(doc, k === 'undo'); if (host) heard(host, k === 'undo' ? 'historyUndo' : 'historyRedo'); return !!host; }
      const c = COMMANDS[k], host = hostFor(doc);
      if (!c) return k === 'justifynone';
      let r, changed = false;
      const ok = act(doc, c[0], (s, h) => { r = c[3](s, h, text); changed = r !== null && r !== false; return r; });
      if (changed) heard(host, c[1], k === 'inserttext' || k === 'createlink' ? text : null);
      return ok;
    },
    cut(doc) { const host = hostFor(doc); if (host && act(doc, '', (s, h) => remove(s, h, true, 'character'))) heard(host, 'deleteByCut'); },
    all(doc, host) { const a = go({ n: host, o: 0 }, true, 'documentboundary'), z = go({ n: host, o: 0 }, false, 'documentboundary'); if (a && z) S.set(doc, a.n, a.o, z.n, z.o); },
    // The input method has other text, for good if `how` is '!', or is no longer heard ('.'). Otherwise `how`
    // says which part of the text is being converted; the caret is at its end. None of it can be stopped.
    compose(host, how, text) {
      const doc = host.ownerDocument, done = how === '!' || !text, before = S.get(doc), lives = () => now === null || holds();
      if (now && (now.host !== host || !holds() || !S.composes())) { letGo(); S.composition('compositiondrop', host); }
      if (how === '.') {
        if (!now) return;
        const said = now.said;
        letGo();
        S.composition('compositionend', host, said);
        return;
      }
      if (now) S.set(doc, now.node, now.from, now.node, now.to); else {
        if (!text || !before || hostOf(before[0]) !== host || hostOf(before[2]) !== host) return;
        if (how === '!') { this.user(host, 'insertText', text); return; }
        S.composition('compositionstart', host, String(S.of(doc)), lives);
      }
      let entry = now && now.entry;
      S.composition('compositionupdate', host, text, lives);
      const tells = (type, data) => { if (host.isConnected) { const e = tell(host, type, { inputType: 'insertCompositionText', data, isComposing: true, cancelable: false }); dispatch(host, e); } };
      tells('beforeinput', text);
      // The page may have done anything by now.
      if (!S.composes() || !host.isConnected || hostFor(doc) !== host) { letGo(); S.composition('compositiondrop', host); return; }
      const st = stateOf(doc), last = st.undo[st.undo.length - 1];
      // All of it is undone as one.
      if (entry && entry === last) entry.key = keyOf(doc);
      const part = /^ (\d+),(\d+)$/.exec(how);
      let at = null;
      now = null;
      act(doc, 'compose', (s, h) => {
        if (!text) return s.empty ? false : remove(s, h, true, 'character');
        if (done) return insertText(s, h, text);
        const [a, z] = type(s, h, text), o = part ? Math.min(a.o + +part[2], z.o) : z.o;
        at = [a, z];
        S.set(doc, a.n, o, a.n, o);
      });
      entry = st.undo[st.undo.length - 1];
      if (at) {
        const [a, z] = at;
        now = { host, node: a.n, from: a.o, to: z.o, went: a.n.data.slice(a.o, z.o), said: text, entry };
        N.edComposing(host[ID], a.n[ID], a.o, z.o, part ? a.o + +part[1] : -1, part ? a.o + +part[2] : -1);
      } else {
        N.edComposing(null);
        if (entry) entry.kind = '';
      }
      tells('input', text || null);
      if (done) S.composition('compositionend', host, text);
    },
    canUndo(doc, redo) { return past(doc, redo ? 'redo' : 'undo'); },
    // Something the user does. The page hears of it first, with the places it is about, and may see to it itself.
    user(host, type, data, transfer = null) {
      const doc = host.ownerDocument;
      const p = S.get(doc);
      if (!p || hostOf(p[0]) !== host || hostOf(p[2]) !== host) return;
      const rich = modeOf(host) === 'rich', history = /^history/.test(type);
      if (/^format/.test(type) && !rich) return;
      const s = plain(doc);
      let over = history ? [] : [[s.a, s.z]];
      const d = /^delete(Content|Word|SoftLine|HardLine)(Backward|Forward)$/.exec(type);
      if (d && s.empty) { const r = reach(s.a, d[2] === 'Backward', BY[d[1]] || 'character'); over = r ? [[r[0], r[1]]] : over; }
      const shown = type === 'insertReplacementText' || (transfer && rich) ? null : data;
      const ev = S.targets(tell(host, 'beforeinput', { inputType: type, data: shown, dataTransfer: transfer && rich ? transfer : null }), over.map(([a, z]) => [a.n, a.o, z.n, z.o]));
      if (!dispatch(host, ev) || !host.isConnected || hostFor(doc) !== host) return;
      if (history) { if (turn(doc, type === 'historyUndo')) heard(host, type); return; }
      let changed = false;
      if (transfer) {
        act(doc, '', (q, h) => {
          const html = rich ? transfer.getData('text/html') : '', text = transfer.getData('text/plain');
          const png = rich && !html && !text ? Array.from(transfer.files).find((f) => /^image\//.test(f.type)) : null;
          if (html) insertNodes(q, h, parse(h, S.tame(html))); else if (png) { const t = parse(h, '<img>'); t.firstChild.setAttribute('src', URL.createObjectURL(png)); insertNodes(q, h, t); } else if (text) insertText(q, h, text); else return false;
          return (changed = true);
        });
        data = rich ? null : data;
      } else {
        const c = USER[type];
        if (!c) return;
        act(doc, c[0], (q, h) => { const r = c[1](q, h, data); changed = r !== null && r !== false; return r; });
      }
      if (changed) heard(host, type, shown, transfer && rich ? transfer : null);
    },
  };
  // The commands in a text field, where there is only text.
  function field(el, k, text) {
    if (k === 'undo' || k === 'redo') { if (!N.edFieldTurn(el[ID], k === 'redo')) return false; heard(el, k === 'undo' ? 'historyUndo' : 'historyRedo'); return true; }
    let a = el.selectionStart, z = el.selectionEnd;
    if (a === null) { a = z = el.value.length; }
    const v = el.value, type = { inserttext: 'insertText', delete: 'deleteContentBackward', forwarddelete: 'deleteContentForward' }[k];
    if (k !== 'inserttext') {
      text = '';
      if (a === z) { if (k === 'delete') a -= (Array.from(v.slice(0, a)).pop() || '').length; else z += (Array.from(v.slice(z))[0] || '').length; }
      if (a === z) return true;
    } else if (el.localName === 'input') text = text.replace(/[\r\n]+/g, ' ');
    if (el.maxLength >= 0) text = text.slice(0, Math.max(0, el.maxLength - (v.length - (z - a))));
    N.edFieldWas(el[ID]);
    el.value = v.slice(0, a) + text + v.slice(z);
    if (el.selectionStart !== null) el.setSelectionRange(a + text.length, a + text.length);
    heard(el, type, k === 'inserttext' ? text : null);
    return true;
  }
})(globalThis);
