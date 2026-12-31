// The tools of the PDF viewer: zoom, fit, the number of the page in view. Without scripts the
// pages, their text and their links are there all the same.
(function () {
  const d = document, view = d.defaultView, root = d.documentElement, $ = (id) => d.getElementById(id);
  const all = $('all'), bar = $('bar'), pages = Array.from(all.children), number = $('number');
  // In a frame the pages scroll in a box of their own; else with the window.
  const box = d.body.className === 'in' ? all : null;
  const at = () => (box ? box.scrollTop : view.scrollY);
  const go = (y) => { if (box) box.scrollTop = y; else view.scrollTo(0, y); };
  // How far down an element is from where the scrolling starts, and how much of the top the bar covers.
  const down = (el) => el.getBoundingClientRect().top + (box ? box.scrollTop - box.getBoundingClientRect().top : view.scrollY);
  const cover = () => (box ? 0 : bar.offsetHeight);
  const room = () => (box ? [box.clientWidth, box.clientHeight] : [root.clientWidth, view.innerHeight - bar.offsetHeight]);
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
    p.insertAdjacentHTML('beforeend', p.firstElementChild.getContext('swish-pdf') || '');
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
  (box || view).addEventListener('scroll', tell);
  view.addEventListener('resize', () => { if (fit) fitted(fit); else tell(); });
  view.addEventListener('hashchange', asked);
  // In a frame, a link into the document moves the box the pages are in.
  d.addEventListener('click', (e) => {
    const a = e.target.closest && e.target.closest('a[href^="#"]');
    if (!a) return;
    const toc = a.closest('details');
    if (toc) toc.open = false;
    const page = pages.indexOf($(a.getAttribute('href').slice(1)));
    if (page >= 0) { e.preventDefault(); show(page); return; }
    const to = box && $(a.getAttribute('href').slice(1));
    if (to) { e.preventDefault(); go(Math.max(0, down(to) + 36)); tell(); }
  });
  // A page wider than the window is made to fit it.
  if (pages[0].offsetWidth > room()[0]) fitted('wide');
  tell();
  asked();
  rest();
})();
