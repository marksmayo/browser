// Works unchanged in Chrome and Firefox: `browser` where it exists, `chrome` otherwise.
var api = typeof browser !== 'undefined' ? browser : chrome;

for (var link of document.querySelectorAll('a[href]')) {
  if (link.hostname && link.hostname !== location.hostname) link.classList.add('reading-external');
}

api.storage.local.get({ visits: 0 }, function (data) {
  var visits = data.visits + 1;
  api.storage.local.set({ visits: visits });
  var badge = document.createElement('div');
  badge.id = 'reading-mode-badge';
  badge.textContent = 'Reading Mode: page ' + visits;
  document.body.appendChild(badge);
});
