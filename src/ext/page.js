// The script of about:extensions. What it shows comes out of packages made by anybody: every
// word of it goes through `esc`.
'use strict';
const $ = (id) => document.getElementById(id);
const ask = (o) => JSON.parse(__swish(JSON.stringify(o)));
const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');
const show = (el, on) => el.classList.toggle('hide', !on);
let waiting = false, drawn = '', question = null, back = null;

// ---------------------------------------------------------------- showing

function icon(v) {
  return v.icon ? '<img class=ic src="' + esc(v.icon) + '" alt="">' : '<span class=ic aria-hidden=true>' + esc(Array.from(v.name)[0].toUpperCase()) + '</span>';
}
function bullets(head, lines, more) {
  return lines.length ? '<p class=head>' + head + '</p><ul class="may' + more + '">' + lines.map((l) => '<li>' + esc(l) + '</li>').join('') + '</ul>' : '';
}
function rights(r) {
  let h = bullets('It may', r.may, '') + bullets('It also asks for this, which Swish gives no extension yet', r.asks, ' later');
  if (!h) h = '<p class=head>It asks for nothing.</p>';
  if (r.lacks.length) h += '<p class=lacks>Swish does not run all of it yet. Left out: ' + esc(r.lacks.join(', ')) + '.</p>';
  return h;
}
function title(v) { return esc(v.name) + ' <small>' + esc(v.version) + '</small>'; }
function row(v) {
  const from = v.kept ? (v.from ? 'Added from ' + v.from : 'Where it was added from was not written down') : 'For this run only, from ' + v.from;
  return '<li class="e' + (v.on ? '' : ' off') + '" data-id="' + esc(v.id) + '">' + icon(v) +
    '<div class=t><h2>' + title(v) + '</h2>' + (v.about ? '<p>' + esc(v.about) + '</p>' : '') + rights(v.rights) + '<p class=from>' + esc(from) + '<br>ID ' + esc(v.id) + '</p></div>' +
    '<div class=acts><button class=sw role=switch data-do=switch aria-checked=' + !!v.on + ' aria-label="' + esc(v.name) + '" title="' + (v.on ? 'On' : 'Off') + '"><i></i></button>' +
    '<button data-do=remove aria-label="Remove ' + esc(v.name) + '">Remove</button></div></li>';
}
function broken(v) {
  return '<li class=e data-id="' + esc(v.id) + '"><div class=t><h2>' + esc(v.id) + '</h2><p>It is installed, but could not be loaded: ' + esc(v.why) + '</p></div>' +
    '<div class=acts><button data-do=remove aria-label="Remove ' + esc(v.id) + '">Remove</button></div></li>';
}

// Where the keyboard is, to be there again when the list has been written afresh.
function place() {
  const at = document.activeElement, li = at && at.closest && at.closest('li.e');
  return li ? [li.dataset.id, at.dataset.do] : null;
}
function rowOf(id) { return Array.from($('list').children).find((li) => li.dataset.id === id); }

function take(r) {
  if (r.waiting) {
    if (!waiting) { waiting = true; setTimeout(wait, 100); }
    return;
  }
  if (r.ask) { confirmAdd(r.ask); return; }
  if (!r.list) return;
  const text = JSON.stringify([r.list, r.broken]);
  if (text !== drawn) {
    const was = place();
    drawn = text;
    $('list').innerHTML = r.list.map(row).join('') + r.broken.map(broken).join('');
    show($('none'), !r.list.length && !r.broken.length);
    if (was) {
      const li = rowOf(was[0]);
      ((li && li.querySelector('[data-do=' + was[1] + ']')) || $('file')).focus();
    }
  }
  if (r.said) { $('said').textContent = r.said; $('said').className = r.bad ? 'bad' : ''; }
  if (r.type) { show($('type'), true); $('path').focus(); }
  // Several were dropped: the next one has its turn.
  if (r.more) take({ waiting: true });
}
function wait() { waiting = false; take(ask({ ask: 'wait' })); }

// ---------------------------------------------------------------- questions

// The safe answer has the keyboard first, so that a key pressed for something else does no harm.
function put(html, yes, no) {
  back = place() || [null, document.activeElement && document.activeElement.id];
  question = { yes, no };
  $('over').innerHTML = '<div class=box role=alertdialog aria-modal=true aria-labelledby=qt>' + html + '</div>';
  show($('over'), true);
  $('main').inert = true;
  $('over').querySelector('[data-do=no]').focus();
}
function answer(yes) {
  const q = question;
  if (!q) return;
  question = null;
  show($('over'), false);
  $('over').innerHTML = '';
  $('main').inert = false;
  const li = back[0] !== null && rowOf(back[0]);
  ((li && li.querySelector('[data-do=' + back[1] + ']')) || $(back[1] || 'file') || $('file')).focus();
  (yes ? q.yes : q.no)();
}
function confirmAdd(v) {
  const over = v.over ? '<p class=warn>It takes the place of ' + esc(v.over) + ', and can read what that stored. Go on only if it is from the same people.</p>' : '';
  put('<div class=who>' + icon(v) + '<div><h2 id=qt>Add ' + title(v) + '?</h2></div></div>' + (v.about ? '<p>' + esc(v.about) + '</p>' : '') + over + rights(v.rights) +
    '<p class=from>From ' + esc(v.from) + '. Swish does not check who made it.</p><div class=row><button data-do=no>Cancel</button><button class=go data-do=yes>Add extension</button></div>',
    () => take(ask({ ask: 'yes', key: v.key })), () => take(ask({ ask: 'no', key: v.key })));
}
function confirmRemove(id, name) {
  put('<h2 id=qt>Remove ' + esc(name) + '?</h2><p>What it stored on this computer is deleted too.</p><div class=row><button data-do=no>Cancel</button><button class=go data-do=yes>Remove</button></div>',
    () => take(ask({ ask: 'remove', id })), () => {});
}

// ---------------------------------------------------------------- what the user does

const does = {
  file() { take(ask({ ask: 'choose' })); },
  folder() { take(ask({ ask: 'choose', folder: true })); },
  path() { take(ask({ ask: 'path', path: $('path').value })); },
  switch(b, li) { take(ask({ ask: 'switch', id: li.dataset.id, on: b.getAttribute('aria-checked') !== 'true' })); },
  remove(b, li) { confirmRemove(li.dataset.id, li.querySelector('h2').firstChild.data.trim()); },
  yes() { answer(true); },
  no() { answer(false); },
};
document.addEventListener('click', (e) => {
  const b = e.target.closest && e.target.closest('[data-do]');
  if (b && (!question || $('over').contains(b))) does[b.dataset.do](b, b.closest('li.e'));
});
document.addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.target === $('path')) does.path();
  if (!question) return;
  if (e.key === 'Escape') { e.preventDefault(); answer(false); }
  if (e.key === 'Tab') {
    // The keyboard stays in the question.
    e.preventDefault();
    const all = Array.from($('over').querySelectorAll('button')), i = all.indexOf(document.activeElement);
    all[(i + (e.shiftKey ? all.length - 1 : 1)) % all.length].focus();
  }
});
// The browser knows the files that are let go here; the page only says that it takes them.
for (const kind of ['dragenter', 'dragover']) document.addEventListener(kind, (e) => { e.preventDefault(); document.body.classList.add('held'); });
document.addEventListener('dragleave', () => document.body.classList.remove('held'));
document.addEventListener('drop', (e) => {
  e.preventDefault();
  document.body.classList.remove('held');
  if (!question) take({ waiting: true });
});
// Another window may have changed the list meanwhile.
const again = () => { if (!question && !waiting) take(ask({ ask: 'list' })); };
window.addEventListener('focus', again);
document.addEventListener('visibilitychange', again);
take(ask({ ask: 'list' }));
