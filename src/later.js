// What few pages use is not made until a script looks for it: service workers and the caches of an
// origin, which are in service.js.
(function (g) {
  'use strict';
  const I = g.__inner, { N, def } = I;
  delete g.__inner;
  // Only pages that came safely have them.
  const safe = g.isSecureContext && /^https?:$/.test(g.location.protocol);
  let made = null, mail = [];
  const make = () => {
    if (!made) {
      made = {};
      g.__later = I;
      try { N.serviceFile(); } finally { delete g.__later; }
      made = I.service;
      for (const m of mail.splice(0)) made.hear(...m);
    }
    return made;
  };
  // What is said to the page before it looks is kept until it does.
  I.serviceSays = (text, buffers) => { if (made) made.hear(text, buffers); else if (mail.length < 1000) mail.push([text, buffers]); };
  const lazy = (o, k, get) => Object.defineProperty(o, k, { get, set(v) { Object.defineProperty(o, k, { value: v, writable: true, enumerable: true, configurable: true }); }, enumerable: false, configurable: true });
  const NAMES = ['caches', 'Cache', 'CacheStorage', 'ServiceWorker', 'ServiceWorkerContainer', 'ServiceWorkerRegistration', 'NavigationPreloadManager', 'StorageManager'];
  const names = (o) => { for (const k of NAMES) lazy(o, k, () => make().names[k]); };
  if (safe) {
    names(g);
    lazy(g.navigator, 'serviceWorker', () => make().container(null));
    lazy(g.navigator, 'storage', () => make().storage);
  }
  // The window of a frame has a container of its own.
  I.frameView = (doc, view) => {
    if (!safe) return;
    names(view);
    const nav = Object.create(g.navigator);
    lazy(nav, 'serviceWorker', () => make().container(doc));
    def(view, 'navigator', nav);
  };
  I.workerNavigator = (nav) => { if (safe) lazy(nav, 'storage', () => make().storage); };
  g.__beService = (url) => { g.__beWorker('', url); make().become(url); };
})(globalThis);
