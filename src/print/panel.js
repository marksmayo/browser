// The panel that asks how to print: which printer, which pages, how many and how, with the sheets
// as they will be beside it. Part of a page of the browser's own. `host` says what is printed:
// `count` pages, `ask(what)` is the way to the printers, `sheet(page, grey)` gives an element that
// shows a page, and `done(said)` tells the user how it went.
function printPanel(host) {
  const d = document, LOOK = `
#print-panel{position:fixed;left:0;top:0;right:0;bottom:0;z-index:4;background:rgba(0,0,0,.55);display:flex;align-items:center;justify-content:center;font:13px sans-serif;color:#eee}
#print-panel .box{display:flex;box-sizing:border-box;width:780px;max-width:96%;height:560px;max-height:94%;background:#323639;border-radius:6px;overflow:hidden;box-shadow:0 6px 30px #000a}
#print-panel .view{flex:1 1 0;min-width:0;background:#525659;display:flex;flex-direction:column}
#print-panel .stage{flex:1 1 0;min-height:0;position:relative}
#print-panel .sheet{position:absolute;background:#fff;overflow:hidden;box-shadow:0 1px 6px #0008}
#print-panel .sheet canvas{position:absolute}
#print-panel .turn{height:34px;display:flex;align-items:center;justify-content:center;gap:10px}
#print-panel .how{flex:none;width:310px;box-sizing:border-box;display:flex;flex-direction:column;padding:14px 16px 12px}
#print-panel h2{font-size:17px;font-weight:600;margin:0 0 10px}
#print-panel .rows{flex:1 1 0;min-height:0;overflow:auto}
#print-panel label{display:flex;align-items:center;min-height:32px;gap:8px}
#print-panel label span{flex:none;width:86px;color:#bdc1c6}
#print-panel select,#print-panel input[type=text]{font:inherit;color:#eee;background:#1e2022;border:1px solid #5f6368;border-radius:3px;height:25px;box-sizing:border-box;padding:0 5px;flex:1 1 0;min-width:0}
#print-panel button{font:inherit;color:#eee;background:#474c50;border:0;border-radius:3px;height:27px;padding:0 14px;margin:0}
#print-panel button.go{background:#1a73e8}#print-panel button:disabled{opacity:.5}
#print-panel .end{display:flex;gap:8px;justify-content:flex-end;padding-top:10px}
#print-panel .why{min-height:17px;padding-top:8px;color:#f6aea9;overflow-wrap:break-word}#print-panel .why.calm{color:#bdc1c6}
@media(max-width:620px){#print-panel .view{display:none}#print-panel .how{width:100%}#print-panel .box{width:340px}}`;
  if (d.getElementById('print-panel')) return;
  const make = (tag, cls, text) => { const e = d.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; return e; };
  const before = d.activeElement, over = make('div'), box = make('div', 'box'), look = make('style', '', LOOK);
  over.id = 'print-panel';
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  box.setAttribute('aria-label', 'Print');
  const view = make('div', 'view'), stage = make('div', 'stage'), turner = make('div', 'turn'), how = make('div', 'how'), rows = make('div', 'rows');
  const back = make('button', '', '\u2039'), on = make('button', '', '\u203a'), where = make('span');
  back.setAttribute('aria-label', 'Sheet before');
  on.setAttribute('aria-label', 'Next sheet');
  turner.append(back, where, on);
  view.append(stage, turner);
  const why = make('div', 'why'), end = make('div', 'end'), no = make('button', '', 'Cancel'), go = make('button', 'go', 'Print');
  why.setAttribute('role', 'status');
  end.append(no, go);
  how.append(make('h2', '', 'Print'), rows, why, end);
  box.append(view, how);
  over.append(look, box);

  const row = (name, el) => { const l = make('label'); l.append(make('span', '', name), el); rows.append(l); el.row = l; el.setAttribute('aria-label', name); return el; };
  const pick = (name, id, all) => { const s = make('select'); s.id = 'print-' + id; fill(s, all); return row(name, s); };
  const type = (name, id, value, hint) => { const i = make('input'); i.type = 'text'; i.id = 'print-' + id; i.value = value; if (hint) i.placeholder = hint; i.autocomplete = 'off'; return row(name, i); };
  function fill(s, all) { s.replaceChildren(...all.map(([v, t]) => { const o = make('option', '', t); o.value = v; return o; })); }
  const printer = pick('Printer', 'printer', [['', 'Looking for printers\u2026']]);
  const which = pick('Pages', 'which', [['', 'All'], ['odd', 'Odd pages only'], ['even', 'Even pages only'], ['some', 'These pages']]);
  const range = type('', 'range', '', 'such as 1-5, 8, 11-13');
  const copies = type('Copies', 'copies', '1');
  const order = pick('In order', 'order', [['yes', 'Copy after copy'], ['no', 'All of a page together']]);
  const turn = pick('Layout', 'turn', [['', 'As the pages are'], ['upright', 'Upright'], ['sideways', 'On its side']]);
  const colour = pick('Colour', 'colour', [['yes', 'Colour'], ['no', 'Black and white']]);
  const sides = pick('Sides', 'sides', [['one', 'On one side'], ['long', 'On both, like a book'], ['short', 'On both, like a pad']]);
  const paper = pick('Paper', 'paper', []);
  const fit = pick('Size', 'fit', [['area', 'Fit to what prints'], ['paper', 'Fit to the paper'], ['actual', 'Actual size'], ['scale', 'Percent of its size']]);
  const scale = type('', 'scale', '100');

  let about = null, sheets = [], at = 0, busy = false, gone = false;
  const show = (el, yes) => { el.row.style.display = yes ? '' : 'none'; };
  const tell = (text, calm) => { why.textContent = text; why.className = calm ? 'why calm' : 'why'; };
  const toFile = () => !!(about && about.file);
  function wants() {
    const p = about && about.papers && about.papers.find((p) => p.id === paper.value);
    return {
      printer: printer.value, pages: which.value === 'some' ? range.value || ',' : which.value, copies: toFile() ? 1 : /^\d+$/.test(copies.value.trim()) ? parseInt(copies.value, 10) : 0,
      collate: order.value === 'yes', turn: turn.value, colour: toFile() || colour.value === 'yes', sides: about && about.both ? sides.value : 'one', paper: paper.value,
      fit: fit.value === 'actual' ? 'scale' : fit.value, scale: fit.value === 'scale' ? parseFloat(scale.value) || 0 : 100,
      // The sheet, for showing how it will be: as much of its edges is not reached on any paper.
      size: p ? p.size : about && about.size, edges: about && about.edges,
    };
  }
  // Show what depends on the choices made, and the sheet in hand.
  function refresh() {
    const real = !!about && !about.file;
    for (const el of [copies, turn, fit]) show(el, real);
    show(range, which.value === 'some');
    show(order, real && copies.value.trim() !== '1');
    show(colour, real && about.colour);
    show(sides, real && about.both);
    show(paper, real && about.papers.length > 1);
    show(scale, real && fit.value === 'scale');
    go.textContent = toFile() ? 'Save' : 'Print';
    const w = wants(), got = host.ask({ do: 'chosen', pages: w.pages });
    let bad = got.error || '';
    sheets = got.pages || [];
    if (!bad && !sheets.length) bad = 'There are no such pages';
    if (!bad && !(w.copies >= 1 && w.copies <= 999)) bad = 'The number of copies is from 1 to 999';
    if (!bad && fit.value === 'scale' && !(w.scale >= 10 && w.scale <= 400)) bad = 'The scale is from 10 to 400 percent';
    // A box that is still to be filled in is no mistake yet.
    if (which.value === 'some' && !range.value.trim()) tell('Say which pages, such as 1-5, 8, 11-13', true); else tell(bad || (about && about.error) || '');
    go.disabled = busy || !!bad || !about || !!about.error;
    at = Math.min(at, Math.max(0, sheets.length - 1));
    draw(w);
  }
  function draw(w) {
    stage.replaceChildren();
    where.textContent = sheets.length ? at + 1 + ' of ' + sheets.length : '';
    back.disabled = at <= 0;
    on.disabled = at >= sheets.length - 1;
    if (!sheets.length || !about || about.error) return;
    const put = host.ask(Object.assign({}, w, { do: 'place', page: sheets[at] }));
    if (put.error) return;
    const wide = stage.clientWidth - 40, high = stage.clientHeight - 30;
    if (wide < 20 || high < 20) return;
    const k = Math.min(wide / put.sheet[0], high / put.sheet[1]), px = (v) => Math.round(v * k) + 'px';
    const sheet = make('div', 'sheet'), page = host.sheet(sheets[at], !w.colour || (!about.file && !about.colour));
    Object.assign(sheet.style, { width: px(put.sheet[0]), height: px(put.sheet[1]), left: Math.round((stage.clientWidth - put.sheet[0] * k) / 2) + 'px', top: Math.round((stage.clientHeight - put.sheet[1] * k) / 2) + 'px' });
    Object.assign(page.style, { left: px(put.at[0]), top: px(put.at[1]), width: px(put.size[0]), height: px(put.size[1]) });
    sheet.append(page);
    stage.append(sheet);
  }
  // Ask for something that takes its time.
  function wait(what, then) {
    if (gone) return;
    const got = host.ask(what());
    if (got.wait) setTimeout(() => wait(what, then), 60); else then(got);
  }
  function changed() {
    about = null;
    refresh();
    const name = printer.value;
    wait(() => ({ do: 'about', printer: name }), (got) => {
      if (printer.value !== name) return;
      about = got.error ? Object.assign({ papers: [] }, got) : got;
      fill(paper, (got.papers || []).map((p) => [p.id, p.name]));
      paper.value = got.paper || '';
      refresh();
    });
  }
  function close() {
    gone = true;
    over.remove();
    if (before && before.focus) before.focus();
  }
  function watch() {
    const got = host.ask({ do: 'progress' });
    if (got.error) { busy = false; no.textContent = 'Cancel'; refresh(); tell(got.error); return; }
    if (got.end !== undefined) { close(); if (got.end) host.done(got.end); return; }
    tell(toFile() ? 'Writing the file\u2026' : 'Printing ' + Math.min(got.done + 1, got.of) + ' of ' + got.of + '\u2026', true);
    setTimeout(watch, 150);
  }
  function start() {
    if (go.disabled || busy) return;
    const got = host.ask(Object.assign(wants(), { do: 'print' }));
    if (got.error) { tell(got.error); return; }
    busy = true;
    go.disabled = true;
    no.textContent = 'Stop';
    watch();
  }
  no.onclick = () => { if (busy) { host.ask({ do: 'stop' }); tell('Stopping\u2026', true); } else close(); };
  go.onclick = start;
  back.onclick = () => { if (at > 0) { at--; refresh(); } };
  on.onclick = () => { if (at < sheets.length - 1) { at++; refresh(); } };
  printer.onchange = changed;
  for (const s of [which, order, turn, colour, sides, paper, fit]) s.onchange = () => { refresh(); if (s === which && s.value === 'some') range.focus(); if (s === fit && s.value === 'scale') scale.focus(); };
  for (const i of [range, copies, scale]) i.oninput = refresh;
  over.addEventListener('mousedown', (e) => { if (e.target === over && !busy) close(); });
  over.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Escape') { e.preventDefault(); no.onclick(); }
    if (e.key === 'Enter' && e.target.localName === 'input') { e.preventDefault(); start(); }
    if (/^p$/i.test(e.key) && (e.ctrlKey || e.metaKey)) e.preventDefault();
    // The Tab key stays within the panel.
    if (e.key === 'Tab') {
      const all = Array.from(over.querySelectorAll('select, input, button')).filter((x) => !x.disabled && x.offsetWidth), i = all.indexOf(d.activeElement);
      if (e.shiftKey ? i <= 0 : i === all.length - 1) { e.preventDefault(); all[e.shiftKey ? all.length - 1 : 0].focus(); }
    }
  });
  d.body.append(over);
  refresh();
  printer.focus();
  wait(() => ({ do: 'printers' }), (got) => {
    if (got.error) { about = { papers: [], error: got.error }; refresh(); return; }
    fill(printer, got.printers.map((p) => [p.id, p.name]));
    const first = got.printers.find((p) => p.default) || got.printers[0];
    printer.value = first.id;
    changed();
  });
}
