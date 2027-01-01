// The tools of the PDF viewer: zoom, fit, the number of the page in view, filling in its form,
// keeping it and printing it. Without scripts the pages, their text and their links are there all the same.
(function () {
  const d = document, view = d.defaultView, root = d.documentElement, $ = (id) => d.getElementById(id);
  const all = $('all'), bar = $('bar'), pages = Array.from(all.children), number = $('number');
  const at = () => view.scrollY, go = (y) => view.scrollTo(0, y);
  // How far down the page an element is, and how much of the top the bar covers.
  const down = (el) => el.getBoundingClientRect().top + view.scrollY;
  const cover = () => bar.offsetHeight;
  const room = () => [root.clientWidth, view.innerHeight - bar.offsetHeight];
  // The way to the document itself, through the canvas of one of its pages.
  const ask = (want, p) => JSON.parse((p || pages[0]).firstElementChild.getContext('swish-pdf', JSON.stringify(want)) || '{}');
  let zoom = 1, fit = '', now = 0;
  const STEPS = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4, 5];

  // The page a little below the top of what is in view.
  function current() {
    const y = at() + cover() + room()[1] / 3;
    let lo = 0, hi = pages.length - 1;
    while (lo < hi) { const m = (lo + hi + 1) >> 1; if (down(pages[m]) <= y) lo = m; else hi = m - 1; }
    return lo;
  }
  // Pages of a long document are shown before their text is read: it is added to those in view,
  // and then to the others a little at a time, so that all of it can be found.
  const late = new Set(pages.filter((p) => p.hasAttribute('data-late')));
  let moved = 0;
  function read(p) {
    if (!late.delete(p)) return;
    p.insertAdjacentHTML('beforeend', ask({ do: 'text' }, p).html || '');
  }
  function rest() {
    if (!late.size) return;
    const start = Date.now();
    if (start - moved < 800) return void setTimeout(rest, 800);
    for (const p of late) { read(p); if (Date.now() - start > 80) break; }
    // How long it takes to lay them out counts too.
    root.offsetHeight;
    setTimeout(rest, Math.max(100, 3 * (Date.now() - start)));
  }

  function tell() {
    now = current();
    if (late.size) { moved = Date.now(); pages.slice(Math.max(0, now - 1), now + 3).forEach(read); }
    if (d.activeElement !== number) number.value = String(now + 1);
  }
  function show(i, along) { go(Math.max(0, down(pages[i]) - cover() - 8 + (along || 0))); tell(); }
  // Everything on the pages is measured in rem, so the size of the root's letters is the zoom.
  function set(z, how) {
    const p = pages[now], before = p.offsetHeight, along = at() + cover() - down(p);
    zoom = Math.min(5, Math.max(0.1, z));
    fit = how || '';
    root.style.fontSize = 16 * zoom + 'px';
    $('size').textContent = Math.round(zoom * 100) + '%';
    $('wide').className = fit === 'wide' ? 'on' : '';
    $('whole').className = fit === 'whole' ? 'on' : '';
    go(Math.max(0, down(p) - cover() + along * (p.offsetHeight / before)));
    tell();
  }
  function fitted(how) {
    const p = pages[now], [w, h] = room();
    const wide = Math.max(w - 24, 50) / (p.offsetWidth / zoom), high = Math.max(h - 16, 50) / (p.offsetHeight / zoom);
    set(how === 'whole' ? Math.min(wide, high) : wide, how);
    if (how === 'whole') show(now);
  }
  const step = (by) => set(by > 0 ? STEPS.find((s) => s > zoom + 0.005) || 5 : STEPS.slice().reverse().find((s) => s < zoom - 0.005) || 0.25);

  // What the address asks for after its #, as readers have it: page=3&zoom=150.
  function asked() {
    const want = {};
    for (const part of (view.location.hash || '').replace(/^#/, '').split('&')) { const [k, v] = part.split('='); if (v) want[k.toLowerCase()] = v; }
    if (/^fith/i.test(want.view || '')) fitted('wide'); else if (/^fit/i.test(want.view || '')) fitted('whole');
    if (parseFloat(want.zoom) > 0) set(parseFloat(want.zoom) / 100);
    const page = parseInt(want.page, 10);
    if (page > 0) show(Math.min(page, pages.length) - 1);
  }

  bar.classList.add('live');
  $('less').onclick = () => step(-1);
  $('more').onclick = () => step(1);
  $('size').onclick = () => set(1);
  $('wide').onclick = () => fitted('wide');
  $('whole').onclick = () => fitted('whole');
  number.onfocus = () => number.select();
  number.onkeydown = (e) => {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    const n = parseInt(number.value, 10);
    number.blur();
    if (n >= 1) show(Math.min(n, pages.length) - 1); else tell();
  };
  number.onblur = tell;
  view.addEventListener('scroll', tell);
  view.addEventListener('resize', () => { if (fit) fitted(fit); else tell(); });
  view.addEventListener('hashchange', asked);
  d.addEventListener('click', (e) => {
    const a = e.target.closest && e.target.closest('a[href^="#"]');
    if (!a) return;
    const toc = a.closest('details');
    if (toc) toc.open = false;
    const page = pages.indexOf($(a.getAttribute('href').slice(1)));
    if (page >= 0) { e.preventDefault(); show(page); }
  });

  // ───── the form ─────

  // Tell the user something, for a while.
  let quiet = 0;
  function say(text) {
    const old = $('note');
    if (old) old.remove();
    const note = d.createElement('div'), words = d.createElement('span');
    note.id = 'note';
    note.setAttribute('role', 'status');
    words.textContent = text;
    note.append(words);
    d.body.append(note);
    clearTimeout(quiet);
    quiet = setTimeout(() => note.remove(), 6000);
  }
  const keep = bar.querySelector('a[download], #keep');
  let filled = false;
  const fieldOf = (e) => (e.target.closest ? e.target.closest('[data-w]') : null);
  const w = (el) => Number(el.getAttribute('data-w'));
  // Have something done to the form, and show what its fields hold then, wherever they are shown.
  function tellForm(want) {
    const got = ask(want);
    if (got.error) say(got.error);
    for (const k of Object.keys(got.holds || {})) {
      const el = all.querySelector('[data-w="' + k + '"]'), v = got.holds[k];
      if (!el) continue;
      if (typeof v === 'boolean') el.checked = v;
      else if (Array.isArray(v)) Array.from(el.options).forEach((o, i) => { if (o.selected !== v.includes(i)) o.selected = v.includes(i); });
      else if (el.value !== String(v)) {
        // Its value was none of the options once, and is again.
        if (v === -1 && !el.querySelector('option[value="-1"]')) { const o = d.createElement('option'); o.value = '-1'; el.prepend(o); }
        el.value = String(v);
      }
    }
    if ('filled' in got) { filled = got.filled; if (keep && keep.id === 'keep') keep.hidden = !filled; }
    return got;
  }
  // Take in what is being typed just now.
  function settle() {
    const el = d.activeElement;
    if (el && el.hasAttribute('data-w') && (el.localName === 'textarea' || el.type === 'text' || el.type === 'password') && !el.readOnly) tellForm({ do: 'write', w: w(el), text: el.value });
  }
  all.addEventListener('change', (e) => {
    const el = fieldOf(e);
    if (!el) return;
    if (el.type === 'checkbox') tellForm({ do: 'tick', w: w(el) });
    else if (el.localName === 'select') tellForm({ do: 'pick', w: w(el), picked: Array.from(el.options).filter((o) => o.selected && o.value !== '-1').map((o) => Number(o.value)) });
    else tellForm({ do: 'write', w: w(el), text: el.value });
  });
  let opts = null;
  const shut = () => { if (opts) { opts.remove(); opts = null; } };
  // The options of a box that also takes text that is none of them.
  function open(button) {
    const k = button.getAttribute('data-more'), el = all.querySelector('[data-w="' + k + '"]'), was = opts && opts.of === k;
    shut();
    if (was || !el) return;
    opts = d.createElement('div');
    opts.of = k;
    opts.className = 'opts';
    Object.assign(opts.style, { left: el.style.left, top: 'calc(' + el.style.top + ' + ' + el.style.height + ')', minWidth: el.style.width });
    for (const text of ask({ do: 'options', w: Number(k) }).options || []) {
      const o = d.createElement('div');
      o.textContent = text;
      o.onclick = () => { shut(); tellForm({ do: 'write', w: Number(k), text }); };
      opts.append(o);
    }
    el.parentNode.append(opts);
  }
  d.addEventListener('click', (e) => {
    const more = e.target.closest && e.target.closest('[data-more]');
    if (more) return void open(more);
    if (opts && !opts.contains(e.target)) shut();
    const el = fieldOf(e);
    if (!el || el.localName !== 'button') return;
    const got = tellForm({ do: 'press', w: w(el) });
    if (got.page !== undefined) show(got.page);
    if (got.go) view.location.href = got.go;
    if (got.send) say('This button would send the form to an address in the file. Swish does not send forms: save the file with what you filled in, and send it yourself.');
    const named = { NextPage: () => show(Math.min(now + 1, pages.length - 1)), PrevPage: () => show(Math.max(now - 1, 0)), FirstPage: () => show(0), LastPage: () => show(pages.length - 1), Print: print };
    if (Object.hasOwn(named, got.viewer)) named[got.viewer]();
  });

  // ───── keeping and printing ─────

  function save(with_it) {
    const got = ask({ do: 'save', filled: with_it });
    say(got.error || got.kept + ' is kept in Downloads (Ctrl+J)');
  }
  const away = () => { const p = $('pick'); if (p) p.remove(); return !!p; };
  if (keep) keep.addEventListener('click', (e) => {
    settle();
    const was = away();
    // As it came, it is kept as any other file that a link leads to.
    if (!filled && keep.id !== 'keep') return;
    e.preventDefault();
    if (was) return;
    const list = d.createElement('div');
    list.id = 'pick';
    for (const [text, with_it] of [['With your changes', true], ['Without your changes', false]]) {
      const b = d.createElement('button');
      b.textContent = text;
      b.onclick = () => { away(); save(with_it); };
      list.append(b);
    }
    bar.append(list);
    list.firstChild.focus();
  });
  d.addEventListener('mousedown', (e) => { const p = $('pick'); if (p && !p.contains(e.target) && e.target !== keep) away(); });
  function print() {
    if (!$('print')) return say('The maker of this PDF does not let it be printed.');
    settle();
    const id = pages[0].firstElementChild.getAttribute('data-swish-pdf').split(':')[0];
    printPanel({
      ask, done: say, count: pages.length,
      sheet(page, grey) { const c = d.createElement('canvas'); c.setAttribute('data-swish-pdf', id + ':' + page + (grey ? ':grey' : ':paper')); return c; },
    });
  }
  if ($('print')) $('print').onclick = print;
  d.addEventListener('keydown', (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'p') { e.preventDefault(); print(); }
    if (e.key === 'Escape') { shut(); away(); }
  });

  // A page wider than the window is made to fit it.
  if (pages[0].offsetWidth > room()[0]) fitted('wide');
  tell();
  asked();
  rest();
})();
