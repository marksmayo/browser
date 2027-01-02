// The script of about:settings. What it shows may have been typed by anybody, or come out of a
// file: every word of it goes through `esc`, or is the value of a field.
'use strict';
const $ = (id) => document.getElementById(id);
const ask = (o) => JSON.parse(__swish(JSON.stringify(o)));
const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');
const show = (el, on) => el.classList.toggle('hide', !on);
let all = [];

// What is done on other pages, beside the settings it belongs to: group, name, what it is, button, address, other words.
const LINKS = [
  ['Appearance', 'Extensions', 'What is added to Swish, and what each may do.', 'Manage extensions', 'about:extensions', 'add-ons addons plugins'],
  ['Privacy', 'Browsing data', 'History, cookies, what sites have stored, the cache and the list of downloads.', 'Choose what to clear', 'about:history#clear', 'delete forget clear cookies cache history storage'],
  ['Appearance', 'Bookmarks', 'Bring them in from another browser or a file, or write them out.', 'Import and export', 'about:bookmarks#port', 'favourites favorites'],
];
// What there is nothing to set about, for those who look for it.
const TOLD = [['Privacy', 'Microphone and clipboard', 'A page that wants to listen or to read what you copied has to ask you, each time anew. No answer is kept for a site.', 'permissions sites camera']];

// ---------------------------------------------------------------- showing

function row(words, text, control, more) {
  return '<div class="s' + (more || '') + '" data-words="' + esc(words.join(' ').toLowerCase()) + '">' + text + control + '</div>';
}
function control(v) {
  const named = ' id="c-' + esc(v.id) + '" aria-labelledby="n-' + esc(v.id) + '" aria-describedby="a-' + esc(v.id) + '"';
  if (v.kind === 'switch') return '<div class=c><button class=sw role=switch' + named + '><i></i></button></div>';
  if (v.kind === 'choice') return '<div class=c><select' + named + '>' + v.choices.map((c) => '<option value="' + esc(c[0]) + '">' + esc(c[1]) + '</option>').join('') + '</select></div>';
  return '<div class=c><input type=text spellcheck=false autocomplete=off' + named + '><button id="k-' + esc(v.id) + '" aria-label="Save: ' + esc(v.name) + '">Save</button></div><p class="why hide" role=alert id="w-' + esc(v.id) + '"></p>';
}
function setting(v) {
  const text = '<div class=t><b id="n-' + esc(v.id) + '">' + esc(v.name) + '</b><p id="a-' + esc(v.id) + '">' + esc(v.about) + '</p><p class="note hide" id="o-' + esc(v.id) + '"></p></div>';
  return row([v.group, v.name, v.about, v.words, ...v.choices.map((c) => c[1])], text, control(v), (v.kind === 'text' ? ' text' : '') + '" data-id="' + esc(v.id));
}
function build(r) {
  const plain = (l, c) => row(l, '<div class=t><b>' + esc(l[1]) + '</b><p>' + esc(l[2]) + '</p></div>', c);
  $('list').innerHTML = r.groups.map((g) => '<section><h2>' + esc(g) + '</h2><div class=card>' + r.list.filter((v) => v.group === g).map(setting).join('') +
    LINKS.filter((l) => l[0] === g).map((l) => plain(l, '<div class=c><a class=b href="' + esc(l[4]) + '">' + esc(l[3]) + '</a></div>')).join('') +
    TOLD.filter((l) => l[0] === g).map((l) => plain(l, '')).join('') + '</div></section>').join('');
}

function take(r, typed) {
  if (!r.list) return;
  if (!all.length) build(r);
  all = r.list;
  show($('private'), r.private);
  for (const v of all) {
    const c = $('c-' + v.id), note = $('o-' + v.id), bad = r.bad && r.of === v.id;
    c.disabled = v.given;
    if (v.kind === 'switch') c.setAttribute('aria-checked', v.value === 'on');
    else if (v.kind === 'choice') {
      // A size that only the command line can give is none of the choices.
      if (!v.choices.some((o) => o[0] === v.value) && !c.querySelector('[data-given]')) c.insertAdjacentHTML('beforeend', '<option data-given value="' + esc(v.value) + '">' + esc(v.value) + '%</option>');
      c.value = v.value;
    } else {
      // What is being typed stays, until it is taken.
      if (v.id === typed ? !bad : document.activeElement !== c) c.value = v.value;
      $('k-' + v.id).disabled = v.given;
      c.setAttribute('aria-invalid', bad);
      $('w-' + v.id).textContent = bad ? r.said : '';
      show($('w-' + v.id), bad);
    }
    note.textContent = v.note;
    show(note, !!v.note);
  }
  if (r.said) { $('said').textContent = r.of ? '' : r.said; $('said').className = r.bad ? 'bad' : ''; }
  sift();
}

// What is looked for: every word of it has to be somewhere in what is said of a setting.
function sift() {
  const words = $('q').value.toLowerCase().split(/\s+/).filter(Boolean);
  let any = false;
  for (const part of $('list').children) {
    let first = true;
    for (const s of part.querySelectorAll('.s')) {
      const v = all.find((a) => a.id === s.dataset.id), on = all.find((a) => v && v.with && a.id === v.with[0]);
      const here = words.every((w) => s.dataset.words.includes(w)) && (!on || on.value === v.with[1]);
      show(s, here);
      s.classList.toggle('first', here && first);
      if (here) first = false;
    }
    show(part, !first);
    any = any || !first;
  }
  show($('none'), !any);
}

// ---------------------------------------------------------------- what the user does

const set = (id, value) => take(ask({ ask: 'set', id, value }), id);
const save = (id) => {
  set(id, $('c-' + id).value);
  if ($('c-' + id).getAttribute('aria-invalid') === 'true') $('c-' + id).focus();
};
$('q').addEventListener('input', sift);
$('list').addEventListener('click', (e) => {
  const b = e.target.closest('button');
  if (!b || b.disabled) return;
  if (b.classList.contains('sw')) set(b.id.slice(2), b.getAttribute('aria-checked') === 'true' ? 'off' : 'on');
  else save(b.id.slice(2));
});
$('list').addEventListener('change', (e) => { if (e.target.tagName === 'SELECT') set(e.target.id.slice(2), e.target.value); });
$('list').addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.target.type === 'text') { e.preventDefault(); save(e.target.id.slice(2)); } });

// The safe answer has the keyboard first.
function question(on) {
  $('over').innerHTML = on ? '<div class=box role=alertdialog aria-modal=true aria-labelledby=qt><h2 id=qt>Set everything back?</h2><p>Every setting on this page is then as it was when Swish was new, and the addresses you typed here are gone. Bookmarks, history, extensions and what sites have stored stay.</p><div class=row><button id=no>Cancel</button><button id=yes class=go>Set back</button></div></div>' : '';
  show($('over'), on);
  $('main').inert = on;
  (on ? $('no') : $('reset')).focus();
}
$('reset').addEventListener('click', () => question(true));
$('over').addEventListener('click', (e) => {
  const id = e.target.id;
  if (id !== 'yes' && id !== 'no') return;
  question(false);
  if (id === 'yes') take(ask({ ask: 'reset' }));
});
document.addEventListener('keydown', (e) => {
  if ($('over').classList.contains('hide')) {
    if (e.key === 'Escape' && document.activeElement === $('q') && $('q').value) { e.preventDefault(); $('q').value = ''; sift(); }
    return;
  }
  if (e.key === 'Escape') { e.preventDefault(); question(false); }
  // The keyboard stays in the question.
  if (e.key === 'Tab') { e.preventDefault(); (document.activeElement === $('no') ? $('yes') : $('no')).focus(); }
});
// Another window, or a menu, may have changed something meanwhile.
const again = () => take(ask({ ask: 'list' }));
window.addEventListener('focus', again);
document.addEventListener('visibilitychange', again);
take(ask({ ask: 'list' }));
