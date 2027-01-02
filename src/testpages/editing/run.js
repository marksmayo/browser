// Each case: a name, markup with the selection marked ([ ] or |, anchor at [ unless written ] first), and commands.
const host = document.createElement('div'); document.body.append(host);
const esc = (s) => s.replace(/\u00a0/g, '&nbsp;').replace(/\n/g, '\\n');
function setUp(html, attrs) {
  host.innerHTML = ''; const e = document.createElement('div'); e.id = 'e'; e.setAttribute('contenteditable', attrs && attrs.ce || 'true'); if (attrs && attrs.style) e.style.cssText = attrs.style; host.append(e);
  e.innerHTML = html;
  const found = {};
  for (const mark of ['[', ']', '|']) {
    const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
    for (let t; (t = w.nextNode());) { const i = t.data.indexOf(mark); if (i < 0) continue;
      t.deleteData(i, 1);
      if (!t.data) { const p = t.parentNode, k = [...p.childNodes].indexOf(t); t.remove(); found[mark] = [p, k];
        for (const m in found) if (found[m][0] === p && m !== mark && found[m][1] > k) found[m][1]--; } else found[mark] = [t, i];
      for (const m in found) if (m !== mark && found[m][0] === t && found[m][1] > i) found[m][1]--;
      break; }
  }
  // Whatever was split into two markers in one text.
  e.focus();
  const s = getSelection();
  if (found['|']) s.collapse(...found['|']); else if (found['[']) s.setBaseAndExtent(...found['['], ...found[']']);
  return e;
}
function show(e) {
  const s = getSelection();
  if (!s.rangeCount || !e.contains(s.anchorNode)) return esc(e.innerHTML) + ' (no selection)';
  const a = [s.anchorNode, s.anchorOffset], f = [s.focusNode, s.focusOffset];
  const open = new Map();
  const put = (n, i, m) => { if (!open.has(n)) open.set(n, []); open.get(n).push([i, m]); };
  if (s.isCollapsed) put(...a, '|'); else { put(...a, '['); put(...f, ']'); }
  const at = (n, i) => (open.get(n) || []).filter((x) => x[0] === i).map((x) => x[1]).join('');
  const text = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/\u00a0/g, '&nbsp;').replace(/\n/g, '\\n');
  const out = (n) => {
    if (n.nodeType === 3) { const all = (open.get(n) || []).sort((x, y) => x[0] - y[0]); let o = '', p = 0; for (const [i, m] of all) { o += text(n.data.slice(p, i)) + m; p = i; } o += text(n.data.slice(p)); return n.data ? o : '""' + o; }
    if (n.nodeType !== 1) return '<!---->';
    const inner = kids(n), outer = n.cloneNode(false).outerHTML, k = outer.lastIndexOf('</');
    return k < 0 ? outer + (inner ? '(' + inner + ')' : '') : outer.slice(0, k) + inner + outer.slice(k);
  };
  const kids = (n) => { let o = ''; n.childNodes.forEach((c, i) => { o += at(n, i).replace(/\|/, '{|}').replace(/\[/, '{[}').replace(/\]/, '{]}') + out(c); }); return o + at(n, n.childNodes.length).replace(/\|/, '{|}').replace(/\[/, '{[}').replace(/\]/, '{]}'); };
  return kids(e);
}
const lines = [];
function run(all) {
  for (const [html, cmds, attrs] of all) {
    let out;
    try {
      const e = setUp(html, attrs), log = [];
      if (attrs && attrs.events) for (const k of ['beforeinput', 'input']) e.addEventListener(k, (v) => log.push(k + ':' + v.inputType + ':' + v.data));
      for (const c of cmds.split(';')) {
        const [name, ...rest] = c.split('='), v = rest.join('=');
        if (name === '?') log.push(v + '=' + document.queryCommandState(v) + '/' + document.queryCommandValue(v) + '/' + document.queryCommandIndeterm(v) + '/' + document.queryCommandEnabled(v));
        else if (name === 'sel') { const s = getSelection(); s.modify(...v.split(',')); }
        else { const ok = document.execCommand(name, false, v === '' ? undefined : v.replace(/~/g, '\n')); if (!ok) log.push(name + ' false'); }
      }
      out = show(e) + (log.length ? '  # ' + log.join(' ') : '');
    } catch (x) { out = 'threw ' + x; }
    document.execCommand('styleWithCSS', false, false); document.execCommand('defaultParagraphSeparator', false, 'div');
    lines.push(html + '  ' + cmds + (attrs ? '  ' + JSON.stringify(attrs) : '') + '\n    ' + out);
  }
}
