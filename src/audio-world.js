// The world the processors of an AudioWorklet live in, on the thread of the sound
// (https://webaudio.github.io/web-audio-api/#AudioWorkletGlobalScope). Calls for each block come
// from src/audio/worklet.rs, which reads and writes the memory of the lists handed to `process`.
(function (g, inner) {
  'use strict';
  const { N, def } = inner, A = N.audio;
  const KEEP = new Set(['console', 'queueMicrotask', 'DOMException', 'Event', 'EventTarget', 'MessageEvent', 'MessagePort', 'MessageChannel', 'ErrorEvent', 'PromiseRejectionEvent', 'structuredClone']);
  const pack = inner.pack, unpack = inner.unpack;
  for (const k of Object.getOwnPropertyNames(g)) if (!k.startsWith('__') && !inner.own.has(k) && !KEEP.has(k)) delete g[k];
  class WorkletGlobalScope { constructor() { throw new TypeError('Illegal constructor'); } }
  class AudioWorkletGlobalScope extends WorkletGlobalScope {}
  Object.setPrototypeOf(g, AudioWorkletGlobalScope.prototype);
  def(g, 'WorkletGlobalScope', WorkletGlobalScope); def(g, 'AudioWorkletGlobalScope', AudioWorkletGlobalScope);

  const classes = new Map(), all = new Map();
  let coming = null;
  class AudioWorkletProcessor {
    constructor() {
      if (!coming) throw new TypeError('Illegal constructor');
      def(this, '_port', coming); coming = null;
    }
    get port() { return this._port; }
  }
  def(g, 'AudioWorkletProcessor', AudioWorkletProcessor);
  const fail = (name, msg) => { throw new DOMException(msg, name); };
  const float = (v, other) => { if (v === undefined) return other; v = +v; if (!Number.isFinite(Math.fround(v))) throw new TypeError('the number is not finite'); return Math.fround(v); };
  const MOST = 3.4028234663852886e38;
  def(g, 'registerProcessor', function registerProcessor(name, cls) {
    if (arguments.length < 2) throw new TypeError('registerProcessor needs a name and a class');
    name = `${name}`;
    if (typeof cls !== 'function') throw new TypeError('a class is needed');
    if (name === '') fail('NotSupportedError', 'the name is empty');
    if (classes.has(name)) fail('NotSupportedError', `'${name}' is taken`);
    try { Reflect.construct(Object, [], cls); } catch (e) { throw new TypeError('a class is needed'); }
    if (cls.prototype === null || typeof cls.prototype !== 'object' && typeof cls.prototype !== 'function') throw new TypeError('its prototype is not an object');
    const list = cls.parameterDescriptors, params = [], names = new Set();
    if (list !== undefined) {
      if (list === null || typeof list[Symbol.iterator] !== 'function') throw new TypeError('parameterDescriptors must be a sequence');
      for (const d of list) {
        if (d === null || typeof d !== 'object' || d.name === undefined) throw new TypeError('a parameter needs a name');
        const rate = d.automationRate === undefined ? 'a-rate' : `${d.automationRate}`, k = `${d.name}`;
        if (rate !== 'a-rate' && rate !== 'k-rate') throw new TypeError(`'${rate}' is not an automation rate`);
        const first = float(d.defaultValue, 0), min = float(d.minValue, -MOST), max = float(d.maxValue, MOST);
        if (names.has(k)) fail('NotSupportedError', `there are two parameters called '${k}'`);
        if (!(min <= first && first <= max)) fail('InvalidStateError', `the default of '${k}' is out of its range`);
        names.add(k);
        params.push([k, first, min, max, rate === 'k-rate']);
      }
    }
    classes.set(name, cls);
    A('tell', JSON.stringify(['registered', name, params]));
  });
  const here = (k, f) => Object.defineProperty(g, k, { get: f, set(v) { def(g, k, v); }, enumerable: true, configurable: true });
  here('currentFrame', () => A('here', 0)); here('currentTime', () => A('here', 0) / A('here', 1)); here('sampleRate', () => Math.fround(A('here', 1))); here('renderQuantumSize', () => A('here', 2));

  // For worklet.rs, and not for the scripts here.
  const own = {};
  own.port = (text, buffers) => { def(g, 'port', unpack(text, buffers)[0][0]); };
  const loaded = new Map();
  own.load = (n, code, url) => {
    if (!loaded.has(url)) loaded.set(url, N.module(code, url, null));
    loaded.get(url).then(() => { A('tell', JSON.stringify(['loaded', n])); }, (e) => {
      let p;
      try { p = pack(e, []); } catch (x) { p = pack(new Error(String(e)), []); }
      A('tell', JSON.stringify(['failed', n, p[0]]), ...p.slice(1));
    });
  };
  // What went wrong, and where: the address, the line and the column.
  const why = (e) => {
    try {
      if (!(e instanceof Error)) return String(e);
      const at = /((?:https?|file|data|blob):[^\s()]*):(\d+):(\d+)/.exec(e.stack) || [];
      return [`${e.name}: ${e.message}`, at[1] || '', at[2] || 0, at[3] || 0].join('\0');
    } catch (x) { return ''; }
  };
  // Answers why it could not be made, if it could not.
  own.processor = (id, name, params, text, buffers) => {
    try {
      const [[options, port]] = unpack(text, buffers);
      coming = port;
      const p = new (classes.get(name))(options);
      if (!(p instanceof AudioWorkletProcessor)) throw new TypeError('not an AudioWorkletProcessor');
      all.set(id, { p, names: params, ins: null, outs: null, params: null });
      return null;
    } catch (e) { return why(e); } finally { coming = null; }
  };
  // New lists for a processor: `counts` has how many channels each input and output has, and how
  // many values each parameter. Answers their buffers, one after the other.
  own.lists = (id, ins, outs, values, q) => {
    const it = all.get(id), flat = [];
    const list = (n) => { const l = new Float32Array(n); flat.push(l.buffer); return l; };
    const sides = (counts) => Object.freeze(Array.from(counts, (n) => Object.freeze(Array.from({ length: n }, () => list(q)))));
    it.ins = sides(ins); it.outs = sides(outs);
    it.params = {};
    values.forEach((n, i) => { it.params[it.names[i]] = list(n); });
    return flat;
  };
  // 1 if it is to go on, 0 if it is done, and a text if it broke.
  own.process = (id) => {
    const it = all.get(id);
    try {
      const f = it.p.process;
      if (typeof f !== 'function') throw new TypeError('the processor has no process()');
      return f.call(it.p, it.ins, it.outs, it.params) ? 1 : 0;
    } catch (e) { all.delete(id); return why(e); }
  };
  own.gone = (id) => { all.delete(id); };
  return own;
});
