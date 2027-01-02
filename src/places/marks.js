// What the about:bookmarks page does. It is given `B` (ask the browser), `$`, `esc`, `icon`,
// `show`, `doing` and `rowOf` by what every one of these pages begins with (see pages.rs).
//
// Everything of the user's that is written into markup goes through `esc`. A bookmark that is a
// script (`n.s`) is shown as text with a label, never as a link: this page must not be where it runs.
// A separator (`n.r`) is a row with a line in it, which is picked, dragged and deleted as the others are.
var q = $('q'), list = $('list'), tree = $('tree'), T = null, cur = 1, moving = false, form = null;
// The row in hand, for the keys; the row a range is picked from; and whether the user is being asked for a file.
var hand = 0, from = 0, waiting = false;

function find(n, id) {
  if (n.id == id) return n;
  for (var i = 0; n.kids && i < n.kids.length; i++) { var f = find(n.kids[i], id); if (f) return f; }
  return null;
}
function node(id) { return find(T.roots[0], id) || find(T.roots[1], id); }
function parentOf(id) {
  function look(n) {
    for (var i = 0; n.kids && i < n.kids.length; i++) { if (n.kids[i].id == id) return n; var f = look(n.kids[i]); if (f) return f; }
    return null;
  }
  return look(T.roots[0]) || look(T.roots[1]);
}
function words() { return q.value.toLowerCase().split(/\s+/).filter(function (w) { return w; }); }
function rows() { return [].slice.call(list.querySelectorAll('.p')); }
function idOf(row) { return +row.getAttribute('data-id'); }
function rowFor(id) { return rows().filter(function (r) { return idOf(r) == id; })[0]; }

// ---------------------------------------------------------------- showing

function take(r) {
  T = r;
  if (!node(cur) || !node(cur).kids) cur = 1;
  $('said').textContent = r.said || '';
  render();
  if (r.waiting && !waiting) { waiting = true; setTimeout(wait, 250); }
}
function ask(o) { moving = false; take(B(o)); }

// The browser asks the user for a file meanwhile: see whether there is an answer.
function wait() {
  var r = B({ ask: 'chosen' });
  if (r.waiting) { setTimeout(wait, 250); return; }
  waiting = false;
  take(r);
  if (r.none) { show($('port'), true); $('path').focus(); }
}

function picks() { return rows().filter(function (r) { return r.firstChild.checked; }).map(idOf); }
// What a command is for: what is picked, or the row in hand.
function meant() { var p = picks(); return p.length ? p : hand && rowFor(hand) ? [hand] : []; }
function sel() {
  var n = picks().length;
  show($('sel'), n > 0);
  $('seln').textContent = moving ? 'Choose the folder to move ' + n + ' to, at the left' : n + ' selected';
  $('moveb').className = moving ? 'on' : '';
}
function pickTo(id, on) {
  var all = rows(), a = all.indexOf(rowFor(from)), b = all.indexOf(rowFor(id));
  if (a >= 0 && b >= 0) for (var i = Math.min(a, b); i <= Math.max(a, b); i++) all[i].firstChild.checked = on;
  sel();
}
function count(n) { var c = 0; for (var i = 0; i < n.kids.length; i++) c += n.kids[i].kids || n.kids[i].r ? 0 : 1; return c; }

function folders(n, d) {
  var h = '<div class="f' + (n.id == cur && !q.value ? ' on' : '') + '" data-do=open data-id=' + n.id + ' style="padding-left:' + (8 + d * 16) + 'px"><span class=fo></span>' + esc(n.t) + '<i>' + count(n) + '</i></div>';
  for (var i = 0; i < n.kids.length; i++) if (n.kids[i].kids) h += folders(n.kids[i], d + 1);
  return h;
}
function row(n, flat) {
  var acts = '<span class=acts>' + (flat ? '<button data-do=where title="Show the folder it is in">Folder</button>' : '<button data-do=up title="Move up">&uarr;</button><button data-do=down title="Move down">&darr;</button>')
    + (n.r ? '' : '<button data-do=edit>Edit</button>') + '<button data-do=del>Delete</button></span>';
  var head = '<div class="p' + (n.id == hand ? ' hand' : '') + '" data-id=' + n.id + '><input type=checkbox class=pick>', end = '<time class=date>' + n.d + '</time>' + acts + '</div>';
  if (n.r) return head + '<span class=line></span>' + acts + '</div>';
  if (n.kids) return head + '<span class=fo></span><span class=name data-do=open data-id=' + n.id + '>' + esc(n.t) + '</span><small>' + n.kids.filter(function (k) { return !k.r; }).length + ' inside</small>' + end;
  var more = (n.k ? '<span class=key title="Typed in the address field, this goes here">' + esc(n.k) + '</span>' : '');
  for (var i = 0; n.g && i < n.g.length; i++) more += '<span class=tag data-do=tag>' + esc(n.g[i]) + '</span>';
  if (n.s) return head + '<span class="ic js">js</span><span class=name>' + esc(n.t || 'A script') + '</span><span class=script title="It runs in the web page on show when you choose it from the bookmarks bar or a list of bookmarks, and not here">script</span>' + more + '<small>' + esc(n.u) + '</small>' + end;
  return head + icon(n) + '<a href="' + esc(n.u) + '">' + esc(n.t || n.u) + '</a>' + more + '<small>' + esc(n.u) + '</small>' + end;
}
function search(n, words, out) {
  if (n.r) return;
  if (n.kids) { for (var i = 0; i < n.kids.length; i++) search(n.kids[i], words, out); return; }
  var hay = (n.t + ' ' + n.u + ' ' + (n.g || []).join(' ') + ' ' + (n.k || '')).toLowerCase();
  for (var i = 0; i < words.length; i++) if (hay.indexOf(words[i]) < 0) return;
  if (out.length < 300) out.push(n);
}
function render() {
  tree.innerHTML = folders(T.roots[0], 0) + folders(T.roots[1], 0);
  var h = '', w = words(), k = node(cur).kids;
  if (w.length) {
    k = []; search(T.roots[0], w, k); search(T.roots[1], w, k);
  }
  for (var i = 0; i < k.length; i++) h += row(k[i], w.length > 0);
  if (!k.length) h = '<p class=none>' + (w.length ? 'No bookmark matches.' : 'This folder is empty. Ctrl+D bookmarks the page you are on.') + '</p>';
  list.innerHTML = h;
  show($('undo'), T.undo > 0);
  show($('paste'), T.clip > 0);
  var f = '';
  for (var i = 0; i < T.found.length; i++) f += '<button data-do=import data-from="' + esc(T.found[i]) + '">Import from ' + esc(T.found[i]) + '</button> ';
  $('found').innerHTML = f;
  sel();
}

function edit(what, n) {
  form = what;
  show($('form'), true);
  var mark = what == 'newmark' || (n && !n.kids);
  show($('fur'), mark); show($('fgr'), mark);
  $('formt').textContent = what == 'newmark' ? 'Add a bookmark' : what == 'newfolder' ? 'New folder' : 'Edit';
  $('ft').value = n ? n.t : ''; $('fu').value = n && n.u ? n.u : '';
  $('fg').value = n && n.g ? n.g.join(', ') : ''; $('fk').value = n && n.k ? n.k : '';
  $('ft').focus();
}
function save() {
  var o = form == 'newfolder' ? { ask: 'add', parent: cur, title: $('ft').value } : { ask: 'edit', id: form, title: $('ft').value };
  if (form == 'newmark') o = { ask: 'add', parent: cur, title: $('ft').value };
  if (form != 'newfolder' && !/ ?off/.test($('fur').className)) { o.url = $('fu').value; o.tags = $('fg').value; o.keyword = $('fk').value; }
  if (form == 'newmark' && !o.url) { $('said').textContent = 'Say what address the bookmark is for'; return; }
  form = null; show($('form'), false); ask(o);
}
function open(id) { cur = id; q.value = ''; hand = 0; from = 0; render(); }

// ---------------------------------------------------------------- dragging

// The bookmarks being dragged: `ids`, from where the button went down, and once the pointer has
// moved that `on`. Where they would go is `drop`.
var drag = null, drop = null, dragged = false;

function inside(ids, id) { return ids.some(function (i) { var n = node(i); return n && find(n, id); }); }
function spot(target, y) {
  var f = target.closest('.f'), r = target.closest('.p');
  if (f) return inside(drag.ids, +f.getAttribute('data-id')) ? null : { into: f, parent: +f.getAttribute('data-id') };
  // Among what was found there is no place between two rows.
  var b = r && r.getBoundingClientRect(), part = r ? (y - b.top) / b.height : 0;
  if (r && node(idOf(r)).kids && !inside(drag.ids, idOf(r)) && (words().length || part > 0.25 && part < 0.75)) return { into: r, parent: idOf(r) };
  if (words().length || inside(drag.ids, cur)) return null;
  if (r) {
    var at = rows().indexOf(r) + (part > 0.5 ? 1 : 0);
    return { parent: cur, at: at, left: b.left, width: b.width, top: part > 0.5 ? b.bottom : b.top };
  }
  if (list.contains(target)) return { into: list, parent: cur };
  return null;
}
function mark() {
  var old = document.querySelectorAll('.into');
  for (var i = 0; i < old.length; i++) old[i].classList.remove('into');
  if (drop && drop.into) drop.into.classList.add('into');
  show($('mark'), !!drop && !drop.into);
  if (drop && !drop.into) { var s = $('mark').style; s.left = drop.left + 'px'; s.top = (drop.top - 1) + 'px'; s.width = drop.width + 'px'; }
  show($('ghost'), !!drag && drag.on);
}
function drift(e) {
  if (!drag) return;
  if (!drag.on && Math.abs(e.clientX - drag.x) + Math.abs(e.clientY - drag.y) > 6) {
    drag.on = dragged = true;
    var n = node(drag.ids[0]);
    $('ghost').textContent = drag.ids.length > 1 ? drag.ids.length + ' together' : n.r ? 'Separator' : n.t || n.u;
  }
  if (!drag.on) return;
  if (e.target != $('mark') && e.target != $('ghost')) drop = spot(e.target, e.clientY);
  var s = $('ghost').style; s.left = (e.clientX + 14) + 'px'; s.top = (e.clientY + 10) + 'px';
  mark();
  // Near an edge of the window the page goes on under the pointer.
  if (e.clientY > window.innerHeight - 30) window.scrollBy(0, 24); else if (e.clientY < 30) window.scrollBy(0, -24);
}
function let_go(done) {
  var d = drag, to = drop;
  drag = drop = null;
  mark();
  if (!done || !d || !d.on || !to) return;
  var o = { ask: 'move', ids: d.ids, parent: to.parent };
  if (to.at !== undefined) o.at = to.at;
  ask(o);
}
document.addEventListener('mousedown', function (e) {
  dragged = false;
  if (e.button || e.target.closest('input,button,.acts')) return;
  var r = e.target.closest('.p'), f = e.target.closest('.f'), id = r ? idOf(r) : f ? +f.getAttribute('data-id') : 0;
  if (!id) return;
  // Not a beginning of picking out text; and the keys are for the rows from here on.
  e.preventDefault();
  if (document.activeElement) document.activeElement.blur();
  if (r) { inHand(id); from = id; }
  if (id > 2) { var p = picks(); drag = { ids: r && p.indexOf(id) >= 0 ? p : [id], x: e.clientX, y: e.clientY, on: false }; }
});
document.addEventListener('mousemove', drift);
document.addEventListener('mouseup', function (e) { drift(e); let_go(true); });
// What a drag ends on was not clicked.
document.addEventListener('click', function (e) { if (dragged) { dragged = false; e.preventDefault(); e.stopPropagation(); } }, true);

// ---------------------------------------------------------------- keys

function inHand(id) {
  hand = id;
  rows().forEach(function (r) { r.classList.toggle('hand', idOf(r) == id); });
}
function step(to, extend) {
  var all = rows();
  if (!all.length) return;
  var r = all[Math.max(0, Math.min(all.length - 1, to))];
  if (!extend) from = idOf(r); else if (!rowFor(from)) from = hand || idOf(r);
  inHand(idOf(r));
  // Enter and the space bar are for the row now, and not for the button that was pressed before.
  if (document.activeElement && document.activeElement.tagName == 'BUTTON') document.activeElement.blur();
  if (extend) { all.forEach(function (o) { o.firstChild.checked = false; }); pickTo(hand, true); }
  var b = r.getBoundingClientRect();
  if (b.top < 0) window.scrollBy(0, b.top - 8); else if (b.bottom > window.innerHeight) window.scrollBy(0, b.bottom - window.innerHeight + 8);
}
document.addEventListener('keydown', function (e) {
  var k = e.key, t = e.target, ctrl = e.ctrlKey || e.metaKey, field = /^(INPUT|TEXTAREA)$/.test(t.tagName) && t.type != 'checkbox';
  if (k == 'Escape') {
    if (drag) let_go(false); else if (form) { form = null; show($('form'), false); } else if (q.value) { q.value = ''; render(); } else unpick();
    return;
  }
  if (field) {
    if (k == 'Enter' && $('form').contains(t)) { e.preventDefault(); save(); }
    if (t == q && (k == 'ArrowDown' || k == 'Enter') && rows().length) { e.preventDefault(); q.blur(); step(0); }
    return;
  }
  if (t.tagName == 'BUTTON' && (k == 'Enter' || k == ' ')) return;
  var all = rows(), at = all.indexOf(rowFor(hand)), n = hand && at >= 0 ? node(hand) : null, page = 10;
  if (k == 'ArrowDown') step(at + 1, e.shiftKey);
  else if (k == 'ArrowUp') step(at < 0 ? all.length : at - 1, e.shiftKey);
  else if (k == 'PageDown') step(at + page, e.shiftKey);
  else if (k == 'PageUp') step(at - page, e.shiftKey);
  else if (k == 'Home') step(0, e.shiftKey);
  else if (k == 'End') step(all.length, e.shiftKey);
  else if (k == ' ' && n) { all[at].firstChild.checked = !all[at].firstChild.checked; from = hand; sel(); }
  else if ((k == 'Enter' || k == 'ArrowRight') && n && n.kids) open(hand);
  else if (k == 'Enter' && n && ctrl) ask({ ask: 'open', ids: [hand] });
  else if (k == 'Enter' && n && !n.s && !n.r) location.href = n.u;
  else if ((k == 'ArrowLeft' || k == 'Backspace') && !words().length && parentOf(cur)) { var was = cur; open(parentOf(cur).id); from = was; inHand(was); }
  else if (k == 'Delete' && meant().length) { ask({ ask: 'remove', ids: meant() }); step(at); }
  else if (k == 'F2' && n && !n.r) edit(hand, n);
  else if (ctrl && k.toLowerCase() == 'a') { all.forEach(function (r) { r.firstChild.checked = true; }); sel(); }
  else if (ctrl && k.toLowerCase() == 'c' && meant().length) ask({ ask: 'copy', ids: meant() });
  else if (ctrl && k.toLowerCase() == 'x' && meant().length) ask({ ask: 'cut', ids: meant() });
  else if (ctrl && k.toLowerCase() == 'v') paste();
  else if (ctrl && k.toLowerCase() == 'z') ask({ ask: 'undo' });
  else return;
  e.preventDefault();
});
function unpick() { moving = false; rows().forEach(function (r) { r.firstChild.checked = false; }); sel(); }
// After the row in hand, or at the end of the folder.
function put(what) { var at = words().length ? -1 : rows().indexOf(rowFor(hand)), o = { ask: what, parent: cur }; if (at >= 0) o.at = at + 1; ask(o); }
function paste() { put('paste'); }

// ---------------------------------------------------------------- pressing

q.addEventListener('input', render);
list.addEventListener('change', sel);
document.addEventListener('click', function (e) {
  var t = doing(e), r = rowOf(e.target);
  if (!t) {
    if (r && e.target.className == 'pick') { if (e.shiftKey && from) pickTo(idOf(r), e.target.checked); from = idOf(r); inHand(from); }
    setTimeout(sel, 0);
    return;
  }
  var what = t.getAttribute('data-do'), id = r ? idOf(r) : 0;
  if (what == 'open') { var to = +t.getAttribute('data-id'); if (moving) ask({ ask: 'move', ids: picks(), parent: to }); else open(to); }
  else if (what == 'where') { var up = parentOf(id); open(up.id); inHand(id); }
  else if (what == 'tag') { q.value = t.textContent; render(); }
  else if (what == 'newmark' || what == 'newfolder') edit(what, null);
  else if (what == 'divide') { q.value = ''; render(); put(what); }
  else if (what == 'edit') edit(id, node(id));
  else if (what == 'nosave') { form = null; show($('form'), false); }
  else if (what == 'save') save();
  else if (what == 'del') ask({ ask: 'remove', ids: [id] });
  else if (what == 'delsel') ask({ ask: 'remove', ids: picks() });
  else if (what == 'opensel') ask({ ask: 'open', ids: picks() });
  else if (what == 'openall') ask({ ask: 'open', ids: [cur] });
  else if (what == 'copysel' || what == 'cutsel') ask({ ask: what == 'cutsel' ? 'cut' : 'copy', ids: picks() });
  else if (what == 'paste') paste();
  else if (what == 'nosel') unpick();
  else if (what == 'move') { moving = !moving; sel(); }
  else if (what == 'up' || what == 'down') { var k = node(cur).kids, at = 0; for (var i = 0; i < k.length; i++) if (k[i].id == id) at = i; ask({ ask: 'move', ids: [id], parent: cur, at: what == 'up' ? Math.max(0, at - 1) : at + 2 }); }
  else if (what == 'sort') ask({ ask: 'sort', id: cur, by: t.getAttribute('data-by') || 'name' });
  else if (what == 'undo') ask({ ask: 'undo' });
  else if (what == 'port') { var p = $('port'); show(p, /off/.test(p.className)); }
  else if (what == 'import') ask({ ask: 'import', from: t.getAttribute('data-from') });
  else if (what == 'importfile') ask({ ask: 'import', from: 'file', path: $('path').value });
  else if (what == 'choose') ask({ ask: 'choose' });
  else if (what == 'export') ask({ ask: 'export' });
});
take(B({ ask: 'tree' }));
if (location.hash == '#port') show($('port'), true);
