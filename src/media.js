// What is behind <audio> (https://html.spec.whatwg.org/multipage/media.html), read when a page
// first has one do something. The file is read and played in src/audio/media.rs, asked through
// `N.audio`. A <video> says of every file that it cannot be played: there are no pictures yet.
(function (g, inner) {
  'use strict';
  const { N, ID, def, dispatch, Event, addTimer } = inner, A = N.audio;
  // Does an element begin by itself? Not in a sandbox without leave for that, nor aloud where no noise is allowed.
  const byItself = (el) => el.autoplay && !inner.barred(el.ownerDocument, 'automatic');
  const aloud = (el) => of(el).muted || A('allowed', el.ownerDocument[ID]);
  const EMPTY = 0, IDLE = 1, LOADING = 2, NONE = 3;
  const illegal = () => { throw new TypeError('Illegal constructor'); };
  const fail = (name, msg) => { throw new DOMException(msg, name); };
  const later = (f) => addTimer(f, 0, [], false);
  const finite = (v) => { v = +v; if (!Number.isFinite(v)) throw new TypeError('the number is not finite'); return v; };
  const KINDS = { NETWORK_EMPTY: 0, NETWORK_IDLE: 1, NETWORK_LOADING: 2, NETWORK_NO_SOURCE: 3, HAVE_NOTHING: 0, HAVE_METADATA: 1, HAVE_CURRENT_DATA: 2, HAVE_FUTURE_DATA: 3, HAVE_ENOUGH_DATA: 4 };

  let making = false;
  const make = (cls, ...args) => { making = true; try { return new cls(...args); } finally { making = false; } };
  class MediaError {
    constructor(code, message) { if (!making) illegal(); def(this, '_', [code, message]); }
    get code() { return this._[0]; }
    get message() { return this._[1]; }
  }
  const CODES = { MEDIA_ERR_ABORTED: 1, MEDIA_ERR_NETWORK: 2, MEDIA_ERR_DECODE: 3, MEDIA_ERR_SRC_NOT_SUPPORTED: 4 };
  for (const o of [MediaError, MediaError.prototype]) for (const k in CODES) Object.defineProperty(o, k, { value: CODES[k], enumerable: true });
  class TimeRanges {
    constructor(list) { if (!making) illegal(); def(this, '_', list); }
    get length() { return this._.length; }
    start(i) { return this._at(arguments, i, 0); }
    end(i) { return this._at(arguments, i, 1); }
  }
  def(TimeRanges.prototype, '_at', function (args, i, side) { if (!args.length) throw new TypeError('an index is needed'); i = i >>> 0; if (i >= this._.length) fail('IndexSizeError', 'there are not that many ranges'); return this._[i][side]; });
  for (const c of [MediaError, TimeRanges]) { Object.defineProperty(c.prototype, Symbol.toStringTag, { value: c.name, configurable: true }); def(g, c.name, c); }

  // ---------------------------------------------------------------- what is known of an element
  // Those with a file open, by its number; and those that play, which are not to be forgotten.
  const open = new Map(), going = new Set();
  const gone = new FinalizationRegistry((num) => { open.delete(num); A('mediaEnd', num); });
  const of = (el) => {
    if (!el._media) def(el, '_media', { num: 0, net: EMPTY, ready: 0, src: '', error: null, paused: true, ended: false, seeking: false, duration: NaN, at: 0, volume: 1, muted: el.hasAttribute('muted'), rate: 1, usual: 1, pitch: true, plays: [], turn: 0, played: [], from: 0, blocked: true, shown: false, wait: null, tell: 0 });
    return el._media;
  };
  // Events go out one after the other, and not once the element has gone on to another file.
  const say = (el, ...names) => { const m = of(el), turn = m.turn; later(() => { for (const k of names) if (m.turn === turn) { dispatch(el, new Event(k)); draw(el); } }); };
  const settle = (m, error) => { for (const [yes, no] of m.plays.splice(0)) if (error) no(error); else yes(); };
  const now = (m) => (m.num && m.ready && !m.ended ? Math.min(m.going && !m.seeking ? A('mediaWhere', m.num) : m.at, m.duration) : m.at);
  const tell = (el, to) => {
    const m = of(el);
    if (!m.num || !m.ready) return;
    const on = !m.paused && !m.ended;
    if (!on && m.going) m.at = now(m);
    m.going = on;
    A('mediaSet', m.num, on, m.muted ? 0 : m.volume, m.rate, el.loop, to === undefined ? null : to, m.pitch);
    if (on) { going.add(el); m.from = to === undefined ? now(m) : to; if (!m.tell) m.tell = addTimer(() => tick(el), 250, [], true); }
    else { going.delete(el); if (m.tell) { g.clearInterval(m.tell); m.tell = 0; } }
  };
  const tick = (el) => { if (of(el).going) { dispatch(el, new Event('timeupdate')); draw(el); } };
  // What has been played, from where it last began to where it is.
  const note = (m, end) => {
    if (!(end > m.from)) return;
    const list = m.played.concat([[m.from, end]]).sort((a, b) => a[0] - b[0]), out = [];
    for (const r of list) { const last = out[out.length - 1]; if (last && r[0] <= last[1] + 0.001) last[1] = Math.max(last[1], r[1]); else out.push([...r]); }
    m.played = out; m.from = end;
  };

  // ---------------------------------------------------------------- getting a file
  const TYPES = [[/^audio\/(wav|wave|x-wav|x-pn-wav|vnd\.wave)$/, /^\s*(1|3|)\s*$/, true], [/^audio\/(mpeg|mp3|x-mp3)$/, /^\s*(mp3|)\s*$/, false], [/^audio\/(mp4|x-m4a|m4a)$/, /^\s*(mp4a\.6[9b]|mp3|flac|opus)\s*$/i, true],
    [/^audio\/(flac|x-flac)$/, /^\s*(flac|)\s*$/, true], [/^(audio|application)\/ogg$/, /^\s*(vorbis|opus|flac|)\s*$/, true], [/^audio\/webm$/, /^\s*(vorbis|opus|)\s*$/, true]];
  const can = (type) => {
    const [what, ...more] = `${type}`.split(';'), kind = TYPES.find((t) => t[0].test(what.trim().toLowerCase()));
    if (!kind) return '';
    const said = more.map((p) => /^\s*codecs\s*=\s*"?([^"]*)"?\s*$/i.exec(p)).find(Boolean);
    if (said) return said[1].split(',').every((c) => kind[1].test(c)) ? 'probably' : '';
    // (An MP4 that does not say what is in it has AAC in it, which is not played.)
    if (!kind[1].test('')) return '';
    return /mpeg|mp3|flac|wav/i.test(what) && !/x-/.test(what) ? (/wav/.test(what) ? 'maybe' : 'probably') : 'maybe';
  };
  const drop = (el, m) => { if (m.going) { m.going = false; going.delete(el); if (m.tell) { g.clearInterval(m.tell); m.tell = 0; } } if (m.num) { open.delete(m.num); gone.unregister(m); A('mediaEnd', m.num); m.num = 0; } };
  function load(el) {
    const m = of(el), was = m.net;
    m.turn++; m.picked = true;
    drop(el, m);
    settle(m, new DOMException('another file was asked for', 'AbortError'));
    if (was === LOADING || was === IDLE) say(el, 'abort');
    if (was !== EMPTY) {
      say(el, 'emptied');
      if (!m.paused) m.paused = true;
      if (m.at || m.ready) say(el, 'timeupdate');
    }
    Object.assign(m, { ready: 0, error: null, ended: false, seeking: false, at: 0, duration: NaN, played: [], net: NONE, rate: m.usual, wait: null, blocked: true });
    pick(el);
  }
  function pick(el) {
    const m = of(el), turn = m.turn;
    later(() => {
      if (m.turn !== turn) return;
      const sources = el.hasAttribute('src') ? null : Array.from(el.children).filter((c) => c.localName === 'source');
      if (sources && !sources.length) { m.net = EMPTY; return; }
      m.net = LOADING;
      dispatch(el, new Event('loadstart'));
      if (m.turn !== turn) return;
      if (!sources) { attempt(el, el.getAttribute('src'), () => lost(el)); return; }
      // Each that says it is of a kind that can be played is tried, until one can.
      let i = 0;
      const next = () => {
        if (m.turn !== turn) return;
        const s = sources[i++];
        if (!s) { m.net = NONE; settle(m, none()); draw(el); return; }
        const type = s.getAttribute('type');
        if (!s.getAttribute('src') || (type && !can(type))) { later(() => { dispatch(s, new Event('error')); next(); }); return; }
        attempt(el, s.getAttribute('src'), () => { dispatch(s, new Event('error')); next(); });
      };
      next();
    });
  }
  const none = () => new DOMException('no supported source was found', 'NotSupportedError');
  const lost = (el) => {
    const m = of(el);
    m.error = make(MediaError, 4, 'the file could not be got, or is of a kind that cannot be played'); m.net = NONE;
    settle(m, none());
    dispatch(el, new Event('error')); draw(el);
  };
  function attempt(el, src, bad) {
    const m = of(el), turn = m.turn, url = !src.trim() ? null : N.resolve(src, el[ID]);
    if (url === null) { later(() => { if (m.turn === turn) bad(); }); return; }
    m.src = url;
    const preload = (el.getAttribute('preload') || '').toLowerCase(), wanted = m.wanted || byItself(el) || !m.paused;
    // With preload="none" nothing is got before somebody would hear it.
    if (preload === 'none' && !wanted) { m.net = IDLE; m.wait = () => { m.wait = null; m.net = LOADING; attempt(el, src, bad); }; say(el, 'suspend'); return; }
    if (!inner.cspAsk('media', url, null, false, el) || el.localName === 'video') { later(() => { if (m.turn === turn) bad(); }); return; }
    const cross = el.getAttribute('crossorigin'), blob = /^blob:/i.test(url) ? N.blobGet(url.replace(/#.*$/, '')) : null;
    const num = A('mediaOpen', url, cross === null ? null : cross.toLowerCase() === 'use-credentials' ? 'include' : 'same-origin', blob ? blob[1] : null);
    if (!num) { later(() => { if (m.turn === turn) bad(); }); return; }
    m.num = num;
    open.set(num, [new WeakRef(el), bad]);
    gone.register(el, num, m);
    if (m.tap) m.tap();
  }
  const HEARD = {
    opened(el, m, [num, why, duration], bad) {
      if (why) { drop(el, m); bad(); return; }
      m.duration = duration === null ? Infinity : duration; m.ready = 1; m.net = IDLE;
      const turn = m.turn, to = m.at;
      for (const k of ['durationchange', 'loadedmetadata', 'loadeddata', 'progress', 'suspend', 'canplay', 'canplaythrough']) {
        if (k === 'loadeddata') m.ready = 4;
        dispatch(el, new Event(k));
        if (m.turn !== turn) return;
      }
      if (to) seek(el, to);
      if (!m.paused) begin(el);
      else if (byItself(el) && m.blocked && aloud(el)) { m.paused = false; m.blocked = false; say(el, 'play'); begin(el); }
      tell(el); draw(el);
    },
    turn(el, m, [num, what]) {
      if (what === 'seeked') { if (--m.seeks > 0) return; m.seeking = false; say(el, 'timeupdate', 'seeked'); return; }
      if (what === 'again') { note(m, m.duration); m.from = 0; say(el, 'seeking', 'timeupdate', 'seeked'); return; }
      if (!m.going || m.seeking) return;
      const end = A('mediaWhere', m.num);
      m.going = false;
      if (!Number.isFinite(m.duration)) { m.duration = end; say(el, 'durationchange'); }
      note(m, m.duration); m.at = m.duration; m.ended = true;
      tell(el);
      say(el, 'timeupdate');
      if (!m.paused) { m.paused = true; say(el, 'pause'); settle(m, new DOMException('it is over', 'AbortError')); }
      say(el, 'ended');
    },
  };
  inner.mediaSays = (kind, what) => {
    const it = open.get(what[0]), el = it && it[0].deref();
    if (el) HEARD[kind](el, of(el), what, it[1]);
  };
  const begin = (el) => { const m = of(el); tell(el); const turn = m.turn; later(() => { if (m.turn !== turn || m.paused) return; dispatch(el, new Event('playing')); settle(m); draw(el); }); };
  const seek = (el, to) => {
    const m = of(el);
    if (m.going) note(m, now(m));
    to = Math.max(0, Math.min(to, m.duration));
    Object.assign(m, { at: to, ended: false, seeking: true, seeks: (m.seeking ? m.seeks : 0) + 1 });
    say(el, 'seeking');
    tell(el, to);
  };

  // ---------------------------------------------------------------- the element
  class HTMLMediaElement {
    get error() { return of(this).error; }
    get networkState() { return of(this).net; }
    get readyState() { return of(this).ready; }
    get currentSrc() { return of(this).src; }
    get paused() { return of(this).paused; }
    get ended() { const m = of(this); return m.ended && !this.loop; }
    get seeking() { return of(this).seeking; }
    get duration() { return of(this).duration; }
    get currentTime() { return now(of(this)); }
    set currentTime(v) { v = finite(v); const m = of(this); if (m.ready) seek(this, v); else m.at = v; }
    fastSeek(v) { this.currentTime = v; }
    get volume() { return of(this).volume; }
    set volume(v) { v = finite(v); if (v < 0 || v > 1) fail('IndexSizeError', 'the volume goes from 0 to 1'); const m = of(this); if (v !== m.volume) { m.volume = v; tell(this); say(this, 'volumechange'); } }
    get muted() { return of(this).muted; }
    set muted(v) { const m = of(this); if (!!v !== m.muted) { m.muted = !!v; tell(this); say(this, 'volumechange'); } }
    get defaultMuted() { return this.hasAttribute('muted'); }
    set defaultMuted(v) { this.toggleAttribute('muted', !!v); }
    get playbackRate() { return of(this).rate; }
    set playbackRate(v) { v = finite(v); if (v < 0 || v && (v < 0.0625 || v > 16)) fail('NotSupportedError', 'this speed cannot be had'); const m = of(this); if (v !== m.rate) { m.rate = v; tell(this); say(this, 'ratechange'); } }
    get defaultPlaybackRate() { return of(this).usual; }
    set defaultPlaybackRate(v) { v = finite(v); const m = of(this); if (v !== m.usual) { m.usual = v; say(this, 'ratechange'); } }
    get preservesPitch() { return of(this).pitch; }
    set preservesPitch(v) { of(this).pitch = !!v; tell(this); }
    // All of a file is there once it is open.
    get buffered() { const m = of(this); return make(TimeRanges, m.ready ? [[0, m.duration]] : []); }
    get seekable() { return this.buffered; }
    get played() { const m = of(this); if (m.going && !m.seeking) note(m, now(m)); return make(TimeRanges, m.played.map((r) => [...r])); }
    canPlayType(type) { if (!arguments.length) throw new TypeError('a type is needed'); return this.localName === 'audio' ? can(type) : ''; }
    load() { load(this); }
    play() {
      const m = of(this);
      if (!aloud(this)) { later(() => draw(this)); return Promise.reject(new DOMException('a page may play sound once its user has done something in it', 'NotAllowedError')); }
      if (m.error && m.error.code === 4) return Promise.reject(none());
      return new Promise((yes, no) => {
        m.plays.push([yes, no]);
        if (!m.picked) load2(this);
        if (m.ended) { seek(this, 0); }
        m.blocked = false;
        if (m.paused) { m.paused = false; say(this, 'play'); if (m.ready < 3) say(this, 'waiting'); else begin(this); }
        else if (m.ready >= 3) { const mine = m.plays.slice(); later(() => { m.plays = m.plays.filter((p) => !mine.includes(p)); for (const p of mine) p[0](); }); }
        if (m.wait) m.wait();
      });
    }
    pause() {
      const m = of(this);
      if (!m.picked) load2(this);
      m.blocked = false;
      if (m.paused) return;
      m.paused = true;
      if (m.going) note(m, now(m));
      tell(this);
      say(this, 'timeupdate', 'pause');
      settle(m, new DOMException('interrupted by pause()', 'AbortError'));
    }
  }
  // As load(), when nobody asked for it: what play() has set stays.
  const load2 = (el) => { const m = of(el); m.picked = true; m.net = NONE; pick(el); };
  for (const o of [g.HTMLMediaElement.prototype]) {
    const all = Object.getOwnPropertyDescriptors(HTMLMediaElement.prototype);
    delete all.constructor;
    for (const k in all) Object.defineProperty(o, k, Object.assign(all[k], { enumerable: true }));
    for (const k in KINDS) Object.defineProperty(o, k, { value: KINDS[k], enumerable: true });
  }

  // ---------------------------------------------------------------- what the page does to one
  // It came into the page, or an attribute of it changed.
  inner.mediaTouched = (el, attr) => {
    const m = of(el);
    if (attr === undefined) m.inPage = true;
    if (attr === 'src' && el.hasAttribute('src')) load(el);
    else if (attr === undefined && !m.picked && (el.hasAttribute('src') || el.querySelector('source'))) load2(el);
    else if (attr === 'autoplay' && byItself(el) && m.ready >= 3 && m.paused && m.blocked && aloud(el)) { m.paused = false; m.blocked = false; say(el, 'play'); begin(el); }
    else if (attr === 'loop') tell(el);
    if (el.localName === 'audio' && el.hasAttribute('controls')) controls(el);
  };
  // Something was taken out of the page. One that was in it falls silent, unless it is put back at once.
  inner.mediaLeft = () => { if (going.size) later(() => { for (const el of going) if (of(el).inPage && !el.isConnected) { of(el).inPage = false; el.pause(); } }); };
  inner.tapped = (el, node) => {
    const m = of(el), go = () => A('mediaTap', m.num, node._.ctx._.id, node._.id);
    m.tap = go;
    if (m.num) go();
  };

  // ---------------------------------------------------------------- its controls
  const two = (n) => String(n).padStart(2, '0');
  const clock = (t) => { if (!Number.isFinite(t)) return '0:00'; t = Math.floor(t); return (t >= 3600 ? Math.floor(t / 3600) + ':' + two(Math.floor(t / 60) % 60) : Math.floor(t / 60)) + ':' + two(t % 60); };
  const CSS = `div{display:flex;align-items:center;gap:6px;box-sizing:border-box;width:100%;height:100%;padding:0 12px;border-radius:27px;background:#f1f3f4;color:#202124;font:13px/1 sans-serif}
button{display:block;flex:none;width:30px;height:30px;padding:0;border:0;border-radius:15px;background:none;color:#202124}button:hover,button:focus{background:#dadce0}button:disabled{opacity:.4}svg{display:block;margin:7px}span{white-space:nowrap}input{flex:1;min-width:20px;margin:0}`;
  const ICONS = { play: 'M3 1l12 7-12 7z', pause: 'M3 1h4v14H3zM9 1h4v14H9z', loud: 'M1 5h3l5-4v14l-5-4H1zM11 4q4 4 0 8z', quiet: 'M1 5h3l5-4v14l-5-4H1z' };
  function controls(el) {
    const m = of(el);
    if (m.ui) { draw(el); return; }
    const d = el.ownerDocument, root = inner.shade(el), ui = m.ui = {};
    const add = (to, tag, set) => { const e = d.createElement(tag); for (const k in set) e.setAttribute(k, set[k]); to.appendChild(e); return e; };
    add(root, 'style', {}).textContent = CSS;
    const box = add(root, 'div', {});
    const button = (icon, press) => {
      const b = add(box, 'button', { type: 'button' });
      b.innerHTML = '<svg width="16" height="16" viewBox="0 0 16 16"><path fill="currentColor"/></svg>';
      b.addEventListener('click', press);
      return [b, b.querySelector('path'), icon];
    };
    ui.play = button('play', () => { if (el.paused) el.play().catch(() => {}); else el.pause(); });
    ui.time = add(box, 'span', {});
    ui.at = add(box, 'input', { type: 'range', min: 0, max: 1000, value: 0, 'aria-label': 'where in the recording' });
    ui.at.addEventListener('input', () => { if (Number.isFinite(m.duration)) el.currentTime = ui.at.value / 1000 * m.duration; });
    ui.loud = button('loud', () => { el.muted = !el.muted; });
    draw(el);
  }
  const put = (b, icon, label) => { if (b[2] !== label) { b[1].setAttribute('d', ICONS[icon]); b[0].setAttribute('aria-label', label); b[2] = label; } };
  function draw(el) {
    const m = of(el), ui = m.ui;
    if (!ui) return;
    put(ui.play, m.paused ? 'play' : 'pause', m.paused ? 'play' : 'pause');
    put(ui.loud, m.muted ? 'quiet' : 'loud', m.muted ? 'unmute' : 'mute');
    const t = now(m), text = clock(t) + ' / ' + clock(m.duration), off = !!m.error;
    if (ui.time.textContent !== text) ui.time.textContent = text;
    if (ui.play[0].disabled !== off) ui.play[0].disabled = off;
    const at = String(m.duration > 0 && Number.isFinite(m.duration) ? Math.round(t / m.duration * 1000) : 0);
    if (ui.at.value !== at) ui.at.value = at;
  }
});
