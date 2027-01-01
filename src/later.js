// What few pages use is not made until a script looks for it: service workers and the caches of an
// origin, which are in service.js.
(function (g) {
  'use strict';
  const I = g.__inner, { N, def } = I;
  delete g.__inner;
  const { defineProperty } = Object, beWorker = g.__beWorker;
  // Only pages that came safely have them.
  const safe = g.isSecureContext && /^https?:$/.test(g.location.protocol);
  let made = null, mail = [];
  const make = () => {
    if (!made) {
      made = {};
      // Nothing of the page's may be there to take it.
      defineProperty(g, '__later', { value: I, configurable: true });
      try { N.serviceFile(); } finally { delete g.__later; }
      made = I.service;
      for (const m of mail.splice(0)) made.hear(...m);
    }
    return made;
  };
  // What is said to the page before it looks is kept until it does.
  I.serviceSays = (text, buffers) => { if (text.startsWith('{"k":"app-')) ofApps(JSON.parse(text)); else if (made) made.hear(text, buffers); else if (mail.length < 1000) mail.push([text, buffers]); };
  // A site that can be kept as an app hears of it, and may have the user asked, who sees to it in
  // the browser's own window.
  const offers = new WeakMap(), { Event } = I, { Promise, DOMException, JSON } = g;
  class BeforeInstallPromptEvent extends Event {
    constructor(type, init) {
      super(type, init);
      const o = { fresh: false, asked: false };
      o.choice = new Promise((f) => { o.answer = f; });
      offers.set(this, o);
    }
    get platforms() { return ['web']; }
    get userChoice() { return offers.get(this).choice; }
    prompt() {
      const o = offers.get(this);
      if (o.asked || !o.fresh) return Promise.reject(new DOMException('the user can be asked once, by an event the browser sent', 'InvalidStateError'));
      if (N.sw('app', '[]') !== 'true') return Promise.reject(new DOMException('the user has to do something first', 'NotAllowedError'));
      o.asked = true;
      return o.choice;
    }
  }
  let offer = null;
  const ofApps = (m) => {
    if (m.k === 'app-clip') { I.clipAnswer(m.yes); return; }
    if (m.k === 'app-offer') {
      const e = new BeforeInstallPromptEvent('beforeinstallprompt', { cancelable: true });
      offer = offers.get(e);
      offer.fresh = true;
      I.dispatch(g, e);
    } else {
      if (offer !== null && offer.asked) offer.answer({ outcome: m.yes ? 'accepted' : 'dismissed', platform: m.yes ? 'web' : '' });
      if (m.yes) I.dispatch(g, new Event('appinstalled'));
    }
  };
  if (safe) {
    def(g, 'BeforeInstallPromptEvent', BeforeInstallPromptEvent);
    g.onbeforeinstallprompt = g.onappinstalled = null;
  }
  // Editing is read when something is first edited.
  I.forSelections.editor = () => {
    if (!I.editor) {
      defineProperty(g, '__later', { value: I, configurable: true });
      try { N.edFile(); } finally { delete g.__later; }
    }
    return I.editor;
  };
  const lazy = (o, k, get) => Object.defineProperty(o, k, { get, set(v) { Object.defineProperty(o, k, { value: v, writable: true, enumerable: true, configurable: true }); }, enumerable: false, configurable: true });
  const NAMES = ['caches', 'Cache', 'CacheStorage', 'ServiceWorker', 'ServiceWorkerContainer', 'ServiceWorkerRegistration', 'NavigationPreloadManager', 'StorageManager'];
  const names = (o) => { for (const k of NAMES) lazy(o, k, () => make().names[k]); };
  if (safe) {
    names(g);
    lazy(g.navigator, 'serviceWorker', () => make().container(null));
    lazy(g.navigator, 'storage', () => make().storage);
  }
  // The window of a frame has a container of its own.
  // One that is held apart from its own origin (`sandbox`), or is in such a one, may have none of it.
  I.frameView = (doc, view) => {
    if (!safe) return;
    names(view);
    const nav = Object.create(g.navigator);
    if (doc._apart) {
      const no = () => { throw new DOMException('This frame is held apart from its origin', 'SecurityError'); };
      lazy(view, 'caches', () => make().closed);
      for (const k of ['serviceWorker', 'storage']) lazy(nav, k, no);
      def(view, 'navigator', nav);
      return;
    }
    lazy(nav, 'serviceWorker', () => make().container(doc));
    def(view, 'navigator', nav);
  };
  I.workerNavigator = (nav) => { if (safe) lazy(nav, 'storage', () => make().storage); };
  g.__beService = (url) => { beWorker('', url); make().become(url); };
})(globalThis);
