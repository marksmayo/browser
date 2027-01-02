// The script of about:downloads. What files are called is for others to say: every word of it
// goes through `esc`.
'use strict';
const $ = (id) => document.getElementById(id);
const ask = (o) => JSON.parse(__swish(JSON.stringify(o)));
const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');
const show = (el, on) => el.classList.toggle('hide', !on);
const WORDS = { pause: 'Pause', go: 'Resume', resume: 'Resume', cancel: 'Cancel', again: 'Start again', fetch: 'Fetch it', open: 'Open', show: 'Show in folder', forget: 'Remove' };
let drawn = '', timer = 0;

function row(v) {
  const name = v.at ? '<a href="' + esc(v.at) + '">' + esc(v.name) + '</a>' : '<b>' + esc(v.name) + '</b>';
  const moves = v.state === 'going' || v.state === 'paused';
  const bar = moves && v.part !== null ? '<div class=bar role=progressbar aria-valuemin=0 aria-valuemax=100 aria-valuenow=' + Math.floor(v.part) + '><i style="width:' + v.part + '%"></i></div>' : '';
  return '<li class="e ' + esc(v.state) + '" data-id="' + esc(v.id) + '"><div class=t>' + name + bar + '<p class=says>' + esc(v.says) + '</p><p class=from>' + esc(v.when) + ' · from ' + esc(v.from) + '</p></div>' +
    '<div class=acts>' + v.does.map((d) => '<button data-do=' + d + ' aria-label="' + WORDS[d] + ' ' + esc(v.name) + '">' + WORDS[d] + '</button>').join('') + '</div></li>';
}
const rowOf = (id) => Array.from($('list').children).find((li) => li.dataset.id === id);

function take(r) {
  if (!r.list) return;
  const text = JSON.stringify(r.list);
  if (text !== drawn) {
    drawn = text;
    // One whose buttons are the same stays as it is, but for what it says: it may be about to be pressed.
    const old = Array.from($('list').children);
    const same = old.length === r.list.length && r.list.every((v, i) => old[i].dataset.id === v.id && old[i].dataset.does === v.does.join() && old[i].dataset.name === v.name);
    const at = document.activeElement, li = at && at.closest && at.closest('li.e'), was = li && [li.dataset.id, at.dataset.do];
    r.list.forEach((v, i) => {
      if (same) {
        const made = document.createElement('ul');
        made.innerHTML = row(v);
        old[i].className = made.firstChild.className;
        old[i].replaceChild(made.querySelector('.t'), old[i].querySelector('.t'));
      }
    });
    if (!same) {
      $('list').innerHTML = r.list.map(row).join('');
      r.list.forEach((v, i) => { const d = $('list').children[i].dataset; d.does = v.does.join(); d.name = v.name; });
      const li = was && rowOf(was[0]);
      if (was) ((li && (li.querySelector('[data-do=' + was[1] + ']') || li.querySelector('button'))) || $('clear')).focus();
    }
  }
  show($('none'), !r.list.length);
  show($('clear'), r.list.length);
  $('none').textContent = r.private ? 'Nothing has been fetched to keep yet. A private window forgets this list when it closes; the files stay.' : 'Nothing has been fetched to keep yet.';
  $('where').textContent = r.folder ? 'Files are kept in ' + r.folder : 'There is no folder for files';
  $('asks').checked = r.ask;
  if (r.said) $('said').textContent = r.said;
  if (r.sure) question(r.sure);
  clearTimeout(timer);
  timer = setTimeout(look, r.list.some((v) => v.state === 'going') ? 400 : 1500);
}
function look() { take(ask({ ask: 'list' })); }

// ---------------------------------------------------------------- before a file that may do harm is opened

let back = null;
function question(v) {
  back = document.activeElement;
  $('over').innerHTML = '<div class=box role=alertdialog aria-modal=true aria-label="Open this file?" data-id="' + esc(v.id) + '"><h2>Open this file?</h2><p><b>' + esc(v.name) + '</b></p><p>It came from ' + esc(v.from) +
    '</p><p>It may be a program, or run one: it could then do anything on this computer that you can. Open it only if you trust where it is from.</p><div class=row><button data-do=yes>Open</button><button class=go data-do=no>Cancel</button></div></div>';
  show($('over'), true);
  $('over').querySelector('[data-do=no]').focus();
}
function close() {
  show($('over'), false);
  $('over').innerHTML = '';
  if (back && back.isConnected) back.focus();
}
document.addEventListener('click', (e) => {
  const b = e.target.closest('button[data-do]');
  if (!b) return;
  const what = b.dataset.do, at = b.closest('[data-id]'), id = at ? at.dataset.id : '';
  if (what === 'yes' || what === 'no') close();
  if (what === 'no') return;
  $('said').textContent = '';
  take(ask({ ask: what, id }));
});
document.addEventListener('keydown', (e) => {
  if ($('over').classList.contains('hide')) return;
  if (e.key === 'Escape') { close(); e.preventDefault(); }
  if (e.key === 'Tab') {
    const all = Array.from($('over').querySelectorAll('button')), i = all.indexOf(document.activeElement);
    all[(i + 1) % all.length].focus();
    e.preventDefault();
  }
});
$('asks').addEventListener('change', () => take(ask({ ask: 'asks', on: $('asks').checked })));
look();
