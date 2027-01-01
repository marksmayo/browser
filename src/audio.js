// Web Audio (https://webaudio.github.io/web-audio-api/): contexts, buffers, nodes and parameters
// as scripts see them. The sound itself is made in src/audio/: each context has a thread there,
// which this file tells what to do through `N.audio`. Read only when a page first asks for one of
// its names (see audio-lazy.js); what it is worth is a function, which that file calls.
(function (g, inner, made) {
  'use strict';
  const { N, def, dispatch, handlerProp, EventTarget, Event } = inner;
  const A = N.audio;
  const fail = (name, msg) => { throw new DOMException(msg || name, name); };
  const illegal = () => { throw new TypeError('Illegal constructor'); };
  let making = false;
  const make = (cls, ...args) => { making = true; try { return new cls(...args); } finally { making = false; } };
  const need = (args, n, what) => { if (args.length < n) throw new TypeError(`${what} needs ${n} argument${n > 1 ? 's' : ''}`); };
  // ---------------------------------------------------------------- what scripts hand over, as Web IDL reads it
  const double = (v) => { v = +v; if (!Number.isFinite(v)) throw new TypeError('the number is not finite'); return v; };
  const float = (v) => { v = Math.fround(+v); if (!Number.isFinite(v)) throw new TypeError('the number is not finite'); return v; };
  const ulong = (v) => +v >>> 0;
  const dict = (v) => { if (v === undefined || v === null) return {}; if (typeof v !== 'object' && typeof v !== 'function') throw new TypeError('the options must be an object'); return v; };
  const seq = (v, f) => { if (v === null || (typeof v !== 'object' && typeof v !== 'function') || typeof v[Symbol.iterator] !== 'function') throw new TypeError('a sequence is needed'); return Array.from(v, (x) => f(x)); };
  const oneOf = (v, list) => { v = `${v}`; if (!list.includes(v)) throw new TypeError(`'${v}' is not one of ${list.join(', ')}`); return v; };
  const time = (v) => { v = double(v); if (v < 0) throw new RangeError('a time cannot be negative: ' + v); return v; };
  const inRange = (v, lo, hi, what, error) => { if (!(v >= lo && v <= hi)) fail(error || 'NotSupportedError', `${what} (${v}) is outside the range [${lo}, ${hi}]`); return v; };
  const numbers = (list) => new Float64Array(list).buffer;
  const floats = (list) => new Float32Array(list).buffer;
  const isFloats = (v) => { if (!(v instanceof Float32Array)) throw new TypeError('a Float32Array is needed'); return v; };
  const attr = (cls, map) => { for (const k of Object.keys(map)) { const [get, set] = [].concat(map[k]); Object.defineProperty(cls.prototype, k, { get, set, enumerable: true, configurable: true }); } };
  const own = (cls, names) => attr(cls, Object.fromEntries(names.map((k) => [k, function () { return this._[k]; }])));
  // The methods of an interface can be counted, as Web IDL has it.
  const shown = (...classes) => { for (const c of classes) for (const k of Object.getOwnPropertyNames(c.prototype)) if (k !== 'constructor') { const d = Object.getOwnPropertyDescriptor(c.prototype, k); d.enumerable = true; Object.defineProperty(c.prototype, k, d); } };
  const MOST = 3.4028234663852886e38, CHANNELS = 32, RATES = [3000, 768000];

  // Contexts that can still be heard of, by number.
  const contexts = new Map();
  // The offline ones, which only have to be held on to while something is due, but may hear of
  // errors and worklets for as long as scripts have them.
  const known = new Map();
  // What goes with something that no script can reach any more is let go of.
  const gone = new FinalizationRegistry((what) => { if (what[0] === 'end') known.delete(what[1]); A(...what); });

  // ---------------------------------------------------------------- sound in memory
  class AudioBuffer {
    constructor(options) {
      if (making) { def(this, '_', options); return; }
      need(arguments, 1, 'AudioBuffer');
      options = dict(options);
      const channels = options.numberOfChannels === undefined ? 1 : ulong(options.numberOfChannels);
      if (options.length === undefined || options.sampleRate === undefined) throw new TypeError('length and sampleRate are required');
      const length = ulong(options.length), rate = float(options.sampleRate);
      inRange(channels, 1, CHANNELS, 'the number of channels');
      if (length === 0) fail('NotSupportedError', 'the number of frames must be more than 0');
      inRange(rate, ...RATES, 'the sample rate');
      let ch;
      try { ch = Array.from({ length: channels }, () => new Float32Array(length)); } catch (e) { fail('NotSupportedError', 'there is no room for this much sound'); }
      def(this, '_', { ch, rate, kept: 0 });
    }
    getChannelData(c) { need(arguments, 1, 'getChannelData'); return this._.ch[channelOf(this, c)]; }
    copyFromChannel(to, c, at) {
      need(arguments, 2, 'copyFromChannel');
      isFloats(to);
      const from = this._.ch[channelOf(this, c)];
      at = at === undefined ? 0 : ulong(at);
      if (at < from.length) to.set(from.subarray(at, at + to.length));
    }
    copyToChannel(from, c, at) {
      need(arguments, 2, 'copyToChannel');
      isFloats(from);
      const to = this._.ch[channelOf(this, c)];
      at = at === undefined ? 0 : ulong(at);
      if (at < to.length) to.set(from.subarray(0, to.length - at), at);
    }
  }
  const channelOf = (b, c) => { c = ulong(c); if (c >= b._.ch.length) fail('IndexSizeError', `there is no channel ${c}`); return c; };
  attr(AudioBuffer, { sampleRate() { return this._.rate; }, length() { return this._.ch[0].length; }, duration() { return this._.ch[0].length / this._.rate; }, numberOfChannels() { return this._.ch.length; } });
  const bufferOf = (channels, rate) => make(AudioBuffer, { ch: channels.map((b) => new Float32Array(b)), rate, kept: 0 });
  // The number the other side knows this sound by, which has a copy of it. The same one again, if
  // nothing was changed since.
  function keep(b) {
    const was = b._.kept;
    b._.kept = A('keep', was, b._.rate, ...b._.ch.map((c) => c.buffer));
    if (b._.kept !== was) { if (was) gone.unregister(b._); gone.register(b, ['drop', b._.kept], b._); }
    return b._.kept;
  }
  const bufferOrNull = (v) => { if (v === null || v === undefined) return null; if (!(v instanceof AudioBuffer)) throw new TypeError('an AudioBuffer is needed'); return v; };

  // ---------------------------------------------------------------- parameters
  const RATE = ['a-rate', 'k-rate'];
  class AudioParam {
    constructor(slots) { if (!making) illegal(); def(this, '_', slots); }
    setValueAtTime(v, t) { need(arguments, 2, 'setValueAtTime'); v = float(v); return plan(this, 'set', v, time(t), 0); }
    linearRampToValueAtTime(v, t) { need(arguments, 2, 'linearRampToValueAtTime'); v = float(v); return plan(this, 'line', v, time(t), 0); }
    exponentialRampToValueAtTime(v, t) {
      need(arguments, 2, 'exponentialRampToValueAtTime');
      v = float(v); t = double(t);
      if (v === 0) throw new RangeError('the value must not be 0');
      return plan(this, 'exp', v, time(t), 0);
    }
    setTargetAtTime(v, t, c) {
      need(arguments, 3, 'setTargetAtTime');
      v = float(v); t = time(t); c = float(c);
      if (c < 0) throw new RangeError('a time constant cannot be negative: ' + c);
      return plan(this, 'target', v, t, c);
    }
    setValueCurveAtTime(values, t, d) {
      need(arguments, 3, 'setValueCurveAtTime');
      values = seq(values, float); t = time(t); d = double(d);
      if (!(d > 0)) throw new RangeError('a duration must be more than 0: ' + d);
      if (values.length < 2) fail('InvalidStateError', 'a curve has at least two values');
      return plan(this, 'curve', floats(values), t, d);
    }
    cancelScheduledValues(t) {
      need(arguments, 1, 'cancelScheduledValues');
      t = time(t);
      const p = this._;
      p.events = p.events.filter((e) => e.t < t && !(e.d > 0 && e.t + e.d > t));
      A('cancel', p.ctx._.id, p.node, p.i, t);
      return this;
    }
    cancelAndHoldAtTime(t) {
      need(arguments, 1, 'cancelAndHoldAtTime');
      const p = this._;
      t = Math.max(time(t), p.ctx.currentTime);
      p.events = p.events.filter((e) => e.t < t);
      for (const e of p.events) if (e.d > 0 && e.t + e.d > t) e.d = t - e.t;
      A('hold', p.ctx._.id, p.node, p.i, t);
      return this;
    }
  }
  const clash = () => fail('NotSupportedError', 'it overlaps with a curve of values');
  function plan(param, kind, v, t, d) {
    const p = param._, now = p.ctx.currentTime;
    t = Math.max(t, now);
    // Long gone events cannot be in the way of anything.
    if (p.events.length > 64) p.events = p.events.filter((e) => e.t + e.d >= now);
    const curve = kind === 'curve';
    for (const e of p.events) if ((e.d > 0 && t >= e.t && t < e.t + e.d) || (curve && e.t > t && e.t < t + d)) clash();
    p.events.push({ t, d: curve ? d : 0 });
    A('plan', p.ctx._.id, p.node, p.i, kind, v, t, d, now);
    return param;
  }
  function assign(param, v) {
    const p = param._, now = p.ctx.currentTime;
    for (const e of p.events) if (e.d > 0 && now >= e.t && now < e.t + e.d) clash();
    p.v = Math.fround(Math.min(Math.max(v, p.min), p.max));
    p.sets++;
    // (What is added to it may bring it back into its range.)
    A('set', p.ctx._.id, p.node, p.i, Math.fround(v), now, p.sets);
  }
  attr(AudioParam, {
    // What was set last counts until the other side has taken notice of it.
    value: [function () { const p = this._; return A('value', p.ctx._.id, p.node, p.i, p.sets, p.v); }, function (v) { assign(this, float(v)); }],
    automationRate: [function () { return this._.slow ? 'k-rate' : 'a-rate'; }, function (v) {
      const p = this._;
      if (!RATE.includes(v = `${v}`)) return;
      if (p.fixed && (v === 'k-rate') !== p.slow) fail('InvalidStateError', 'the rate of this parameter cannot be changed');
      p.slow = v === 'k-rate';
      A('rate', p.ctx._.id, p.node, p.i, p.slow);
    }],
    defaultValue() { return this._.first; }, minValue() { return this._.min; }, maxValue() { return this._.max; },
  });
  // `spec` is [default, least, most, k-rate, whether that stays]
  const paramOf = (ctx, node, i, spec, v) => {
    const [first, min = -MOST, max = MOST, slow = false, fixed = false] = spec;
    return make(AudioParam, { ctx, node, i, first: Math.fround(first), min: Math.fround(min), max: Math.fround(max), slow, fixed, v: Math.fround(Math.min(Math.max(v, min), max)), sets: 0, events: [] });
  };

  // ---------------------------------------------------------------- nodes
  const MODES = ['max', 'clamped-max', 'explicit'], MEANS = ['speakers', 'discrete'];
  const nodes = new WeakMap();
  // What sets a kind of node apart: its parameters, and what can be said of its channels.
  class AudioNode extends EventTarget {
    constructor(ctx, kind, shape) {
      if (!making) illegal();
      super();
      const { inputs = 1, outputs = 1, count = 2, mode = 0, means = 0, params = {}, values = {}, more = [], buffers = [], id } = shape;
      const c = ctx._, _ = { ctx, id: id || c.next++, kind, inputs, outputs, count, mode, means, rules: shape.rules, outs: new Map(), params: {} };
      def(this, '_', _);
      const flat = [];
      Object.keys(params).forEach((k, i) => {
        const p = _.params[k] = paramOf(ctx, _.id, i, params[k], values[k] === undefined ? params[k][0] : values[k]);
        flat.push(p._.v, p._.first, p._.min, p._.max, +p._.slow);
      });
      if (id) return;
      A('add', c.id, _.id, kind, numbers([inputs, outputs, count, mode, 1 - means, ...more]), numbers(flat), ...buffers);
      gone.register(this, ['free', c.id, _.id]);
    }
    connect(to, output, input) {
      need(arguments, 1, 'connect');
      const param = to instanceof AudioParam;
      if (!param && !(to instanceof AudioNode)) throw new TypeError('sound goes to an AudioNode or an AudioParam');
      output = output === undefined ? 0 : ulong(output);
      input = param || input === undefined ? 0 : ulong(input);
      const t = to._;
      if (output >= this._.outputs) fail('IndexSizeError', `there is no output ${output}`);
      if (!param && input >= t.inputs) fail('IndexSizeError', `there is no input ${input}`);
      if (t.ctx !== this._.ctx) fail('InvalidAccessError', 'the two are not of the same context');
      if (!this._.outs.has(to)) this._.outs.set(to, new Set());
      this._.outs.get(to).add(output * 65536 + input);
      wire('connect', this, to, output, input);
      return param ? undefined : to;
    }
    disconnect(to, output, input) {
      const outs = this._.outs;
      const cut = (fits) => {
        let found = false;
        for (const [t, set] of outs) for (const w of set) if (fits(t, w >>> 16, w & 65535)) { found = true; set.delete(w); if (!set.size) outs.delete(t); wire('disconnect', this, t, w >>> 16, w & 65535); }
        return found;
      };
      if (arguments.length === 0) { cut(() => true); return; }
      const param = to instanceof AudioParam, node = to instanceof AudioNode;
      if (!param && !node) {
        if (arguments.length > 1 || typeof to === 'object' && to !== null) throw new TypeError('sound goes to an AudioNode or an AudioParam');
        const o = ulong(to);
        if (o >= this._.outputs) fail('IndexSizeError', `there is no output ${o}`);
        cut((t, a) => a === o);
        return;
      }
      if (output !== undefined) { output = ulong(output); if (output >= this._.outputs) fail('IndexSizeError', `there is no output ${output}`); }
      if (node && input !== undefined) { input = ulong(input); if (input >= to._.inputs) fail('IndexSizeError', `there is no input ${input}`); } else input = undefined;
      if (!cut((t, a, b) => t === to && (output === undefined || a === output) && (input === undefined || b === input))) fail('InvalidAccessError', 'the two are not connected');
    }
  }
  const wire = (op, from, to, output, input) => {
    const t = to._, c = t.ctx._.id;
    if (to instanceof AudioParam) A(op, c, from._.id, output, t.node, t.i, true); else A(op, c, from._.id, output, t.id, input, false);
  };
  const shaped = (n) => A('shape', n._.ctx._.id, n._.id, n._.count, n._.mode, 1 - n._.means);
  const rule = (n, what, v) => { if (n._.rules) n._.rules.call(n, what, v); };
  attr(AudioNode, {
    context() { return this._.ctx; }, numberOfInputs() { return this._.inputs; }, numberOfOutputs() { return this._.outputs; },
    channelCount: [function () { return this._.count; }, function (v) {
      v = ulong(v);
      if (v !== this._.count) rule(this, 'count', v);
      inRange(v, 1, CHANNELS, 'the number of channels');
      this._.count = v; shaped(this);
    }],
    channelCountMode: [function () { return MODES[this._.mode]; }, function (v) {
      const i = MODES.indexOf(`${v}`);
      if (i < 0) return;
      if (i !== this._.mode) rule(this, 'mode', MODES[i]);
      this._.mode = i; shaped(this);
    }],
    channelInterpretation: [function () { return MEANS[this._.means]; }, function (v) {
      const i = MEANS.indexOf(`${v}`);
      if (i < 0) return;
      if (i !== this._.means) rule(this, 'means', MEANS[i]);
      this._.means = i; shaped(this);
    }],
  });
  const act = (n, what, ...more) => A('act', n._.ctx._.id, n._.id, what, ...more);
  // The context a node is made for, and its options.
  function begin(args, ctx, options, kind) {
    need(args, 1, kind);
    if (!(ctx instanceof BaseAudioContext)) throw new TypeError('a node is made for a context');
    options = dict(options);
    const o = {};
    for (const [k, f] of [['channelCount', ulong], ['channelCountMode', (v) => oneOf(v, MODES)], ['channelInterpretation', (v) => oneOf(v, MEANS)]]) if (options[k] !== undefined) o[k] = f(options[k]);
    return [options, o];
  }
  const channels = (n, o) => { for (const k in o) n[k] = o[k]; };
  // The numbers that options give parameters.
  const given = (options, params) => { const out = {}; for (const k in params) if (options[k] !== undefined) out[k] = float(options[k]); return out; };
  const params = (cls, names) => attr(cls, Object.fromEntries(names.map((k) => [k, function () { return this._.params[k]; }])));
  // `super` has to be called with `making` set, which is let go of once it is done.
  const ready = (...a) => { making = true; return a; };
  const only = (error, list) => function (what, v) { const r = list[what]; if (r && !r(v, this)) fail(error, `this node does not take ${what === 'count' ? 'this number of channels' : what === 'mode' ? 'this way of counting channels' : 'this meaning of channels'}`); };
  const never = () => false;
  const AT_MOST_TWO = only('NotSupportedError', { count: (v) => v <= 2, mode: (v) => v !== 'max' });

  // ---------------------------------------------------------------- sources that start and stop
  class AudioScheduledSourceNode extends AudioNode {
    start(when) { begun(this, when === undefined ? 0 : time(when)); }
    stop(when) {
      when = when === undefined ? 0 : time(when);
      if (!this._.started) fail('InvalidStateError', 'it was not started');
      act(this, 'stop', when);
    }
  }
  handlerProp(AudioScheduledSourceNode, ['ended']);
  function begun(n, when, offset, length) {
    if (n._.started) fail('InvalidStateError', 'it was started before');
    n._.started = true;
    // Until it has ended somebody may want to hear of that.
    n._.ctx._.playing.set(n._.id, n);
    act(n, 'start', when, offset === undefined ? 0 : offset, length === undefined ? -1 : length);
    wake(n._.ctx);
  }
  const NEVER_RATE = true;
  const SPEED = { playbackRate: [1, -MOST, MOST, true, NEVER_RATE], detune: [0, -MOST, MOST, true, NEVER_RATE] };
  class AudioBufferSourceNode extends AudioScheduledSourceNode {
    constructor(ctx, options) {
      const [o] = begin(arguments, ctx, options, 'AudioBufferSourceNode');
      const buffer = o.buffer === undefined ? undefined : bufferOrNull(o.buffer), v = given(o, SPEED);
      const loop = !!o.loop, from = o.loopStart === undefined ? 0 : double(o.loopStart), to = o.loopEnd === undefined ? 0 : double(o.loopEnd);
      super(...ready(ctx, 'player', { inputs: 0, params: SPEED, values: v })); making = false;
      Object.assign(this._, { buffer: null, set: false, loop, from, to });
      if (buffer) this.buffer = buffer;
      if (loop || from || to) looped(this);
    }
    start(when, offset, duration) {
      when = when === undefined ? 0 : time(when);
      offset = offset === undefined ? undefined : time(offset);
      duration = duration === undefined ? undefined : time(duration);
      if (this._.started) fail('InvalidStateError', 'it was started before');
      if (this._.buffer) sounds(this);
      begun(this, when, offset, duration);
    }
  }
  const sounds = (n) => act(n, 'sound', n._.buffer ? keep(n._.buffer) : 0);
  const looped = (n) => act(n, 'loop', n._.loop, n._.from, n._.to);
  attr(AudioBufferSourceNode, {
    buffer: [function () { return this._.buffer; }, function (b) {
      b = bufferOrNull(b);
      if (b && this._.set) fail('InvalidStateError', 'it was given a buffer before');
      if (b) this._.set = true;
      this._.buffer = b;
      if (this._.started || !b) sounds(this);
    }],
    loop: [function () { return this._.loop; }, function (v) { this._.loop = !!v; looped(this); }],
    loopStart: [function () { return this._.from; }, function (v) { this._.from = double(v); looped(this); }],
    loopEnd: [function () { return this._.to; }, function (v) { this._.to = double(v); looped(this); }],
  });
  params(AudioBufferSourceNode, ['playbackRate', 'detune']);
  const OFFSET = { offset: [1] };
  class ConstantSourceNode extends AudioScheduledSourceNode {
    constructor(ctx, options) {
      const [o] = begin(arguments, ctx, options, 'ConstantSourceNode');
      super(...ready(ctx, 'constant', { inputs: 0, params: OFFSET, values: given(o, OFFSET) })); making = false;
    }
  }
  params(ConstantSourceNode, ['offset']);

  class PeriodicWave {
    constructor(ctx, options) {
      if (!(ctx instanceof BaseAudioContext)) throw new TypeError('a wave is made for a context');
      const o = dict(options);
      let re = o.real === undefined ? null : seq(o.real, float), im = o.imag === undefined ? null : seq(o.imag, float);
      if (re && im && re.length !== im.length) fail('IndexSizeError', 'the two lists are not as long as each other');
      if (!re && !im) { re = [0, 0]; im = [0, 1]; }
      const n = (re || im).length;
      if (n < 2) fail('IndexSizeError', 'a wave has at least two numbers');
      const id = A('wave', ctx._.rate, floats(re || new Array(n).fill(0)), floats(im || new Array(n).fill(0)), !o.disableNormalization);
      def(this, '_', { id, ctx });
      gone.register(this, ['drop', id]);
    }
  }
  const TONES = ['sine', 'square', 'sawtooth', 'triangle', 'custom'];
  const tone = (rate) => ({ frequency: [440, -rate / 2, rate / 2], detune: [0, -153600, 153600] });
  class OscillatorNode extends AudioScheduledSourceNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'OscillatorNode');
      let type = o.type === undefined ? 'sine' : oneOf(o.type, TONES);
      const wave = o.periodicWave;
      if (wave !== undefined && !(wave instanceof PeriodicWave)) throw new TypeError('periodicWave must be a PeriodicWave');
      if (type === 'custom' && !wave) fail('InvalidStateError', 'a custom type needs a periodicWave');
      const spec = tone(ctx._.rate);
      super(...ready(ctx, 'oscillator', { inputs: 0, params: spec, values: given(o, spec) })); making = false;
      this._.type = 'sine';
      channels(this, ch);
      if (wave) this.setPeriodicWave(wave); else if (type !== 'sine') this.type = type;
    }
    setPeriodicWave(w) {
      need(arguments, 1, 'setPeriodicWave');
      if (!(w instanceof PeriodicWave)) throw new TypeError('a PeriodicWave is needed');
      if (w._.ctx !== this._.ctx) fail('InvalidAccessError', 'the wave is of another context');
      this._.type = 'custom';
      act(this, 'wave', w._.id);
    }
  }
  attr(OscillatorNode, { type: [function () { return this._.type; }, function (v) {
    const i = TONES.indexOf(`${v}`);
    if (i < 0) return;
    if (i === 4) { if (this._.type !== 'custom') fail('InvalidStateError', 'a custom type is set with setPeriodicWave'); return; }
    this._.type = TONES[i];
    act(this, 'tone', i);
  }] });
  params(OscillatorNode, ['frequency', 'detune']);

  // ---------------------------------------------------------------- nodes sound goes through
  const GAIN = { gain: [1] };
  class GainNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'GainNode');
      super(...ready(ctx, 'gain', { params: GAIN, values: given(o, GAIN) })); making = false;
      channels(this, ch);
    }
  }
  params(GainNode, ['gain']);
  class DelayNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'DelayNode');
      const most = o.maxDelayTime === undefined ? 1 : double(o.maxDelayTime);
      if (!(most > 0 && most < 180)) fail('NotSupportedError', `the longest delay (${most}) must be more than 0 and less than 180`);
      const spec = { delayTime: [0, 0, most] };
      super(...ready(ctx, 'delay', { params: spec, values: given(o, spec), more: [most] })); making = false;
      channels(this, ch);
    }
  }
  params(DelayNode, ['delayTime']);
  const FILTERS = ['lowpass', 'highpass', 'bandpass', 'lowshelf', 'highshelf', 'peaking', 'notch', 'allpass'];
  const filter = (rate) => ({ frequency: [350, 0, rate / 2], detune: [0, -153600, 153600], Q: [1], gain: [0, -MOST, 1541.273681640625] });
  class BiquadFilterNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'BiquadFilterNode');
      const type = o.type === undefined ? 'lowpass' : oneOf(o.type, FILTERS), spec = filter(ctx._.rate);
      super(...ready(ctx, 'biquad', { params: spec, values: given(o, spec), more: [FILTERS.indexOf(type)] })); making = false;
      this._.type = type;
      channels(this, ch);
    }
    getFrequencyResponse(hz, mag, phase) {
      need(arguments, 3, 'getFrequencyResponse');
      const p = (k) => this._.params[k].value;
      response(hz, mag, phase, () => A('response', FILTERS.indexOf(this._.type), this._.ctx._.rate, hz.slice().buffer, numbers([p('frequency'), p('detune'), p('Q'), p('gain')]), numbers([])));
    }
  }
  function response(hz, mag, phase, ask) {
    for (const a of [hz, mag, phase]) isFloats(a);
    if (hz.length !== mag.length || hz.length !== phase.length) fail('InvalidAccessError', 'the three arrays must be as long as each other');
    const [m, p] = ask();
    mag.set(new Float32Array(m)); phase.set(new Float32Array(p));
  }
  attr(BiquadFilterNode, { type: [function () { return this._.type; }, function (v) { const i = FILTERS.indexOf(`${v}`); if (i >= 0) { this._.type = FILTERS[i]; act(this, 'kind', i); } }] });
  params(BiquadFilterNode, ['frequency', 'detune', 'Q', 'gain']);
  class IIRFilterNode extends AudioNode {
    constructor(ctx, options) {
      need(arguments, 2, 'IIRFilterNode');
      const [o, ch] = begin(arguments, ctx, options, 'IIRFilterNode');
      if (o.feedforward === undefined || o.feedback === undefined) throw new TypeError('feedforward and feedback are required');
      const b = seq(o.feedforward, double), a = seq(o.feedback, double);
      for (const l of [b, a]) inRange(l.length, 1, 20, 'the number of coefficients');
      if (b.every((v) => v === 0)) fail('InvalidStateError', 'not every feedforward coefficient can be 0');
      if (a[0] === 0) fail('InvalidStateError', 'the first feedback coefficient cannot be 0');
      super(...ready(ctx, 'iir', { buffers: [numbers(b), numbers(a)] })); making = false;
      Object.assign(this._, { b, a });
      channels(this, ch);
    }
    getFrequencyResponse(hz, mag, phase) {
      need(arguments, 3, 'getFrequencyResponse');
      response(hz, mag, phase, () => A('response', -1, this._.ctx._.rate, hz.slice().buffer, numbers(this._.b), numbers(this._.a)));
    }
  }
  const OVER = ['none', '2x', '4x'];
  class WaveShaperNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'WaveShaperNode');
      const curve = o.curve === undefined ? null : new Float32Array(seq(o.curve, float)), over = o.oversample === undefined ? 'none' : oneOf(o.oversample, OVER);
      super(...ready(ctx, 'shaper', {})); making = false;
      Object.assign(this._, { curve: null, over: 'none' });
      channels(this, ch);
      if (curve) this.curve = curve;
      if (over !== 'none') this.oversample = over;
    }
  }
  attr(WaveShaperNode, {
    curve: [function () { return this._.curve; }, function (v) {
      if (v !== null && v !== undefined) { isFloats(v); if (v.length < 2) fail('InvalidStateError', 'a curve has at least two values'); } else v = null;
      // What is done to the list later does not count.
      this._.curve = v && v.slice();
      act(this, 'curve', v ? this._.curve.buffer : null);
    }],
    oversample: [function () { return this._.over; }, function (v) { const i = OVER.indexOf(`${v}`); if (i >= 0) { this._.over = OVER[i]; act(this, 'over', i); } }],
  });
  class ConvolverNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'ConvolverNode');
      const buffer = o.buffer === undefined ? null : bufferOrNull(o.buffer);
      super(...ready(ctx, 'convolver', { mode: 1, rules: AT_MOST_TWO })); making = false;
      Object.assign(this._, { buffer: null, even: !o.disableNormalization });
      channels(this, ch);
      if (buffer) this.buffer = buffer;
    }
  }
  attr(ConvolverNode, {
    buffer: [function () { return this._.buffer; }, function (b) {
      b = bufferOrNull(b);
      if (b && b._.rate !== this._.ctx._.rate) fail('NotSupportedError', 'the buffer must have the rate of the context');
      if (b && ![1, 2, 4].includes(b._.ch.length)) fail('NotSupportedError', 'the buffer must have 1, 2 or 4 channels');
      this._.buffer = b;
      act(this, 'room', b ? keep(b) : 0, this._.even);
    }],
    normalize: [function () { return this._.even; }, function (v) { this._.even = !!v; }],
  });
  const PRESS = { threshold: [-24, -100, 0, true, true], knee: [30, 0, 40, true, true], ratio: [12, 1, 20, true, true], attack: [0.003, 0, 1, true, true], release: [0.25, 0, 1, true, true] };
  class DynamicsCompressorNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'DynamicsCompressorNode');
      super(...ready(ctx, 'compressor', { mode: 1, rules: AT_MOST_TWO, params: PRESS, values: given(o, PRESS) })); making = false;
      channels(this, ch);
    }
  }
  attr(DynamicsCompressorNode, { reduction() { return A('reduction', this._.ctx._.id, this._.id); } });
  params(DynamicsCompressorNode, Object.keys(PRESS));
  const PAN = { pan: [0, -1, 1] };
  class StereoPannerNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'StereoPannerNode');
      super(...ready(ctx, 'stereo', { mode: 1, rules: AT_MOST_TWO, params: PAN, values: given(o, PAN) })); making = false;
      channels(this, ch);
    }
  }
  params(StereoPannerNode, ['pan']);
  const PLACE = { positionX: [0], positionY: [0], positionZ: [0], orientationX: [1], orientationY: [0], orientationZ: [0] };
  const MODELS = ['equalpower', 'HRTF'], DISTANCE = ['linear', 'inverse', 'exponential'];
  const PANNER = [['refDistance', 1], ['maxDistance', 10000], ['rolloffFactor', 1], ['coneInnerAngle', 360], ['coneOuterAngle', 360], ['coneOuterGain', 0]];
  const SANE = {
    refDistance: (v) => { if (v < 0) throw new RangeError('refDistance cannot be negative'); },
    maxDistance: (v) => { if (v <= 0) throw new RangeError('maxDistance must be more than 0'); },
    rolloffFactor: (v) => { if (v < 0) throw new RangeError('rolloffFactor cannot be negative'); },
    coneOuterGain: (v) => { if (!(v >= 0 && v <= 1)) fail('InvalidStateError', 'coneOuterGain must be from 0 to 1'); },
  };
  class PannerNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'PannerNode');
      const model = o.panningModel === undefined ? 'equalpower' : oneOf(o.panningModel, MODELS), fall = o.distanceModel === undefined ? 'inverse' : oneOf(o.distanceModel, DISTANCE);
      const place = {};
      for (const [k, first] of PANNER) { place[k] = o[k] === undefined ? first : double(o[k]); if (SANE[k]) SANE[k](place[k]); }
      super(...ready(ctx, 'panner', { mode: 1, rules: AT_MOST_TWO, params: PLACE, values: given(o, PLACE) })); making = false;
      Object.assign(this._, { model: 'equalpower', fall, place });
      channels(this, ch);
      placed(this);
      if (model !== 'equalpower') this.panningModel = model;
    }
    setPosition(x, y, z) { need(arguments, 3, 'setPosition'); at(this, ['positionX', 'positionY', 'positionZ'], [x, y, z]); }
    setOrientation(x, y, z) { need(arguments, 3, 'setOrientation'); at(this, ['orientationX', 'orientationY', 'orientationZ'], [x, y, z]); }
  }
  const at = (n, names, list) => { list = list.map(float); names.forEach((k, i) => { assign(n._.params[k], list[i]); }); };
  const placed = (n) => act(n, 'place', DISTANCE.indexOf(n._.fall), ...PANNER.map(([k]) => n._.place[k]));
  attr(PannerNode, Object.fromEntries(PANNER.map(([k]) => [k, [function () { return this._.place[k]; }, function (v) { v = double(v); if (SANE[k]) SANE[k](v); this._.place[k] = v; placed(this); }]])));
  attr(PannerNode, {
    panningModel: [function () { return this._.model; }, function (v) { const i = MODELS.indexOf(`${v}`); if (i >= 0) { this._.model = MODELS[i]; act(this, 'kind', i); } }],
    distanceModel: [function () { return this._.fall; }, function (v) { if (DISTANCE.includes(v = `${v}`)) { this._.fall = v; placed(this); } }],
  });
  params(PannerNode, Object.keys(PLACE));
  class ChannelSplitterNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'ChannelSplitterNode');
      const n = o.numberOfOutputs === undefined ? 6 : ulong(o.numberOfOutputs);
      inRange(n, 1, CHANNELS, 'the number of outputs', 'IndexSizeError');
      super(...ready(ctx, 'splitter', { outputs: n, count: n, mode: 2, means: 1, rules: only('InvalidStateError', { count: never, mode: never, means: never }) })); making = false;
      channels(this, ch);
    }
  }
  class ChannelMergerNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'ChannelMergerNode');
      const n = o.numberOfInputs === undefined ? 6 : ulong(o.numberOfInputs);
      inRange(n, 1, CHANNELS, 'the number of inputs', 'IndexSizeError');
      super(...ready(ctx, 'merger', { inputs: n, count: 1, mode: 2, rules: only('InvalidStateError', { count: never, mode: never }) })); making = false;
      channels(this, ch);
    }
  }
  class AnalyserNode extends AudioNode {
    constructor(ctx, options) {
      const [o, ch] = begin(arguments, ctx, options, 'AnalyserNode');
      const size = o.fftSize === undefined ? 2048 : ulong(o.fftSize), low = o.minDecibels === undefined ? -100 : double(o.minDecibels), high = o.maxDecibels === undefined ? -30 : double(o.maxDecibels);
      const smooth = o.smoothingTimeConstant === undefined ? 0.8 : double(o.smoothingTimeConstant);
      fits(size); smooths(smooth);
      if (low >= high) fail('IndexSizeError', 'minDecibels must be less than maxDecibels');
      super(...ready(ctx, 'analyser', {})); making = false;
      Object.assign(this._, { size, low, high, smooth }); keeps(this);
      channels(this, ch);
    }
    getFloatFrequencyData(to) { need(arguments, 1, 'getFloatFrequencyData'); isFloats(to); const d = spectrum(this); to.set(d.subarray(0, to.length)); }
    getByteFrequencyData(to) {
      need(arguments, 1, 'getByteFrequencyData');
      if (!(to instanceof Uint8Array)) throw new TypeError('a Uint8Array is needed');
      const d = spectrum(this), { low, high } = this._, k = 1 / (high - low);
      for (let i = 0, n = Math.min(to.length, d.length); i < n; i++) to[i] = Math.max(0, Math.min(255, Math.floor(255 * k * (d[i] - low))));
    }
    getFloatTimeDomainData(to) { need(arguments, 1, 'getFloatTimeDomainData'); isFloats(to); const d = lately(this); to.set(d.subarray(0, to.length)); }
    getByteTimeDomainData(to) {
      need(arguments, 1, 'getByteTimeDomainData');
      if (!(to instanceof Uint8Array)) throw new TypeError('a Uint8Array is needed');
      const d = lately(this);
      for (let i = 0, n = Math.min(to.length, d.length); i < n; i++) to[i] = Math.max(0, Math.min(255, Math.floor(128 * (1 + d[i]))));
    }
  }
  const fits = (n) => { if (n < 32 || n > 32768 || n & (n - 1)) fail('IndexSizeError', `fftSize (${n}) must be a power of two from 32 to 32768`); };
  const smooths = (v) => { if (!(v >= 0 && v <= 1)) fail('IndexSizeError', 'smoothingTimeConstant must be from 0 to 1'); };
  const spectrum = (n) => new Float32Array(A('spectrum', n._.ctx._.id, n._.id, n._.size, n._.smooth));
  // More is kept than usual only for those who ask.
  const keeps = (n) => { if (n._.size > 2048) lately(n); };
  const lately = (n) => new Float32Array(A('heard', n._.ctx._.id, n._.id, n._.size));
  attr(AnalyserNode, {
    fftSize: [function () { return this._.size; }, function (v) { v = ulong(v); fits(v); this._.size = v; keeps(this); }],
    frequencyBinCount() { return this._.size / 2; },
    minDecibels: [function () { return this._.low; }, function (v) { v = double(v); if (v >= this._.high) fail('IndexSizeError', 'minDecibels must be less than maxDecibels'); this._.low = v; }],
    maxDecibels: [function () { return this._.high; }, function (v) { v = double(v); if (v <= this._.low) fail('IndexSizeError', 'maxDecibels must be more than minDecibels'); this._.high = v; }],
    smoothingTimeConstant: [function () { return this._.smooth; }, function (v) { v = double(v); smooths(v); this._.smooth = v; }],
  });
  class AudioDestinationNode extends AudioNode {
    constructor(ctx, n) {
      const offline = ctx._.offline;
      const rules = function (what, v) { if (offline && what !== 'means') fail('InvalidStateError', 'the destination of an offline context stays as it is'); if (what === 'count' && v > n) fail('IndexSizeError', `there are only ${n} channels`); };
      super(ctx, 'destination', { id: 1, count: n, mode: 2, outputs: 0, rules });
      this._.most = n;
    }
  }
  attr(AudioDestinationNode, { maxChannelCount() { return this._.most; } });
  const EARS = { positionX: [0], positionY: [0], positionZ: [0], forwardX: [0], forwardY: [0], forwardZ: [-1], upX: [0], upY: [1], upZ: [0] };
  class AudioListener {
    constructor(ctx) { if (!making) illegal(); const p = {}; Object.keys(EARS).forEach((k, i) => { p[k] = paramOf(ctx, 2, i, EARS[k], EARS[k][0]); }); def(this, '_', { params: p }); }
    setPosition(x, y, z) { need(arguments, 3, 'setPosition'); at(this, ['positionX', 'positionY', 'positionZ'], [x, y, z]); }
    setOrientation(x, y, z, ux, uy, uz) { need(arguments, 6, 'setOrientation'); at(this, ['forwardX', 'forwardY', 'forwardZ', 'upX', 'upY', 'upZ'], [x, y, z, ux, uy, uz]); }
  }
  params(AudioListener, Object.keys(EARS));

  // ---------------------------------------------------------------- sound that the page makes itself
  class AudioProcessingEvent extends Event {
    constructor(type, init) {
      need(arguments, 2, 'AudioProcessingEvent');
      init = dict(init);
      if (!(init.inputBuffer instanceof AudioBuffer) || !(init.outputBuffer instanceof AudioBuffer) || init.playbackTime === undefined) throw new TypeError('playbackTime, inputBuffer and outputBuffer are required');
      super(type, init);
      def(this, '_', { playbackTime: double(init.playbackTime), inputBuffer: init.inputBuffer, outputBuffer: init.outputBuffer });
    }
  }
  own(AudioProcessingEvent, ['playbackTime', 'inputBuffer', 'outputBuffer']);
  class ScriptProcessorNode extends AudioNode {
    constructor(ctx, size, ins, outs) {
      if (!making) illegal();
      super(ctx, 'script', { count: ins || 1, mode: 2, more: [size, outs], rules: only('NotSupportedError', { count: never, mode: never }) });
      Object.assign(this._, { size, heard: ins, made: outs });
      // It can hear as long as its context does, whether or not the page holds on to it.
      ctx._.scripts.set(this._.id, this);
    }
  }
  attr(ScriptProcessorNode, { bufferSize() { return this._.size; } });
  handlerProp(ScriptProcessorNode, ['audioprocess']);
  function scripted(n, playbackTime, heard) {
    const { ctx, size, heard: ins, made: outs } = n._, rate = ctx._.rate;
    const zeros = (k) => Array.from({ length: k }, () => new ArrayBuffer(size * 4));
    const outputBuffer = bufferOf(zeros(outs || 1), rate);
    heard.push(...zeros(Math.max(0, ins - heard.length)));
    if (inner.listens(n, 'audioprocess') || n.onaudioprocess) dispatch(n, new AudioProcessingEvent('audioprocess', { playbackTime, inputBuffer: bufferOf(ins ? heard : zeros(1), rate), outputBuffer }));
    act(n, 'made', ...outputBuffer._.ch.slice(0, outs).map((c) => c.buffer));
  }

  // ---------------------------------------------------------------- contexts
  class BaseAudioContext extends EventTarget {
    constructor(offline, n, length, rate, q, wanted) {
      if (!making) illegal();
      super();
      const [id, real, most] = A('open', offline, n, length, rate, q, ...wanted);
      const _ = { id, rate: Math.fround(real), q, offline, state: 'suspended', next: 3, playing: new Map(), scripts: new Map(), worklets: new Map(), worlds: new Map(), asked: new Map(), count: 1 };
      def(this, '_', _);
      _.destination = make(AudioDestinationNode, this, offline ? n : most); making = true;
      _.listener = make(AudioListener, this);
    }
    createBuffer(n, length, rate) { need(arguments, 3, 'createBuffer'); return new AudioBuffer({ numberOfChannels: n, length, sampleRate: rate }); }
    createAnalyser() { return new AnalyserNode(this); }
    createBiquadFilter() { return new BiquadFilterNode(this); }
    createBufferSource() { return new AudioBufferSourceNode(this); }
    createChannelMerger(n) { return new ChannelMergerNode(this, { numberOfInputs: n }); }
    createChannelSplitter(n) { return new ChannelSplitterNode(this, { numberOfOutputs: n }); }
    createConstantSource() { return new ConstantSourceNode(this); }
    createConvolver() { return new ConvolverNode(this); }
    createDelay(most) { return new DelayNode(this, { maxDelayTime: most }); }
    createDynamicsCompressor() { return new DynamicsCompressorNode(this); }
    createGain() { return new GainNode(this); }
    createIIRFilter(feedforward, feedback) { need(arguments, 2, 'createIIRFilter'); return new IIRFilterNode(this, { feedforward, feedback }); }
    createOscillator() { return new OscillatorNode(this); }
    createPanner() { return new PannerNode(this); }
    createPeriodicWave(real, imag, more) { need(arguments, 2, 'createPeriodicWave'); return new PeriodicWave(this, { real, imag, disableNormalization: dict(more).disableNormalization }); }
    createScriptProcessor(size, ins, outs) {
      size = size === undefined ? 0 : ulong(size); ins = ins === undefined ? 2 : ulong(ins); outs = outs === undefined ? 2 : ulong(outs);
      if (size === 0) size = this._.offline ? 512 : 2048;
      if (size < 256 || size > 16384 || size & (size - 1)) fail('IndexSizeError', `the size of the buffer (${size}) must be 0 or a power of two from 256 to 16384`);
      if (ins === 0 && outs === 0) fail('IndexSizeError', 'there must be channels to come in or to go out');
      for (const n of [ins, outs]) inRange(n, 0, CHANNELS, 'the number of channels', 'IndexSizeError');
      if (size % this._.q) fail('NotSupportedError', `the size of the buffer (${size}) is no multiple of that of a block (${this._.q})`);
      return make(ScriptProcessorNode, this, size, ins, outs);
    }
    createStereoPanner() { return new StereoPannerNode(this); }
    createWaveShaper() { return new WaveShaperNode(this); }
    decodeAudioData(bytes, ok, bad) {
      try {
        if (this._.gone) fail('InvalidStateError', 'the document of the context is not shown');
        need(arguments, 1, 'decodeAudioData');
        if (!(bytes instanceof ArrayBuffer)) throw new TypeError('an ArrayBuffer is needed');
        for (const f of [ok, bad]) if (f !== undefined && f !== null && typeof f !== 'function') throw new TypeError('the callbacks must be functions');
        if (bytes.detached) fail('DataCloneError', 'the buffer is detached');
      } catch (e) {
        if (e.name === 'DataCloneError' && bad) inner.addTimer(() => bad(e), 0, [], false);
        return Promise.reject(e);
      }
      return ask(this, (n) => A('decode', this._.id, n, this._.rate, bytes.transfer()), true).then((list) => {
        const b = bufferOf(list, this._.rate);
        if (ok) inner.addTimer(() => ok(b), 0, [], false);
        return b;
      }, () => {
        const e = new DOMException('Unable to decode audio data', 'EncodingError');
        if (bad) inner.addTimer(() => bad(e), 0, [], false);
        throw e;
      });
    }
  }
  attr(BaseAudioContext, {
    destination() { return this._.destination; }, sampleRate() { return this._.rate; }, listener() { return this._.listener; }, state() { return this._.state; }, renderQuantumSize() { return this._.q; },
    currentTime() { const _ = this._; return (_.last === undefined ? A('frame', _.id) : _.last) / _.rate; },
  });
  handlerProp(BaseAudioContext, ['statechange']);
  // Ask for something that is answered later, under a number.
  // `stays` if it is answered even once the context is closed.
  const ask = (ctx, f, stays) => new Promise((yes, no) => { const n = ctx._.count++; contexts.set(ctx._.id, ctx); ctx._.asked.set(n, [yes, no, stays]); f(n); });
  const answer = (ctx, n, ok, v) => { const p = ctx._.asked.get(n); ctx._.asked.delete(n); if (p) p[ok ? 0 : 1](v); };
  const become = (ctx, state) => {
    if (ctx._.state === state || ctx._.state === 'closed') return;
    ctx._.state = state;
    inner.addTimer(() => dispatch(ctx, new Event('statechange')), 0, [], false);
  };
  const quantum = (v, rate) => {
    if (v === undefined || v === 'default') return 128;
    if (v === 'hardware') return 128;
    if (typeof v === 'string' && !/^\s*[+-]?[\d.]/.test(v)) throw new TypeError(`'${v}' is not a size of rendering`);
    v = ulong(v);
    return inRange(v, 1, Math.floor(6 * rate), 'renderSizeHint');
  };

  class AudioSinkInfo { constructor() { if (!making) illegal(); } get type() { return 'none'; } }
  class AudioContext extends BaseAudioContext {
    constructor(options) {
      const o = dict(options);
      const hint = o.latencyHint === undefined ? 'interactive' : typeof o.latencyHint === 'number' ? double(o.latencyHint) : oneOf(o.latencyHint, ['balanced', 'interactive', 'playback']);
      const rate = o.sampleRate === undefined ? 0 : float(o.sampleRate);
      if (o.sampleRate !== undefined) inRange(rate, ...RATES, 'the sample rate');
      const sink = o.sinkId === undefined ? '' : sinkOf(o.sinkId);
      const q = quantum(o.renderSizeHint, rate || 48000);
      const latency = typeof hint === 'number' ? Math.min(Math.max(hint, 0.01), 0.5) : { interactive: 0.01, balanced: 0.025, playback: 0.1 }[hint];
      super(...ready(false, 2, 0, rate, q, [latency, sink])); making = false;
      Object.assign(this._, { latency: Math.max(latency, 2 * q / this._.rate), sink, held: false, begun: 0 });
      contexts.set(this._.id, this);
      if (sink && !A('sinks').includes(sink)) { this._.held = true; inner.addTimer(() => dispatch(this, new Event('error')), 0, [], false); return; }
      // It starts by itself, where pages may make a noise.
      if (A('allowed')) goOn(this).catch(() => {});
    }
    resume() {
      if (this._.state === 'closed') return Promise.reject(new DOMException('the context is closed', 'InvalidStateError'));
      this._.held = false;
      // Until the user has done something on the page the promise waits.
      if (!A('allowed')) { warn(); return new Promise((yes, no) => { (this._.hopes = this._.hopes || []).push([yes, no]); }); }
      return goOn(this);
    }
    suspend() {
      if (this._.state === 'closed') return Promise.reject(new DOMException('the context is closed', 'InvalidStateError'));
      this._.held = true;
      return ask(this, (n) => A('suspend', this._.id, n)).then(() => { become(this, 'suspended'); });
    }
    close() {
      if (this._.state === 'closed' || this._.closing) return Promise.reject(new DOMException('the context is closed', 'InvalidStateError'));
      this._.closing = true;
      for (const [n, [, no, kind]] of this._.asked) if (kind === 'sink') { this._.asked.delete(n); no(new DOMException('the context is closed', 'InvalidStateError')); }
      return ask(this, (n) => A('close', this._.id, n)).then(() => {
        become(this, 'closed');
        this._.last = A('frame', this._.id);
        A('end', this._.id);
        this._.playing.clear(); this._.scripts.clear();
        for (const [, no] of (this._.hopes || []).splice(0)) no(new DOMException('the context is closed', 'InvalidStateError'));
        for (const [n, [, no, stays]] of this._.asked) if (stays !== true) { this._.asked.delete(n); no(new DOMException('the context is closed', 'InvalidStateError')); }
        rest(this);
      });
    }
    getOutputTimestamp() {
      if (this._.state !== 'running') return { contextTime: 0, performanceTime: 0 };
      return { contextTime: Math.max(0, this.currentTime - this.outputLatency), performanceTime: performance.now() };
    }
    createMediaElementSource(mediaElement) { need(arguments, 1, 'createMediaElementSource'); return new MediaElementAudioSourceNode(this, { mediaElement }); }
    createMediaStreamSource(mediaStream) { need(arguments, 1, 'createMediaStreamSource'); return new MediaStreamAudioSourceNode(this, { mediaStream }); }
    createMediaStreamTrackSource(mediaStreamTrack) { need(arguments, 1, 'createMediaStreamTrackSource'); return new MediaStreamTrackAudioSourceNode(this, { mediaStreamTrack }); }
    createMediaStreamDestination() { return new MediaStreamAudioDestinationNode(this); }
  }
  let warned = false;
  const warn = () => { if (!warned) { warned = true; console.warn('The AudioContext was not allowed to start. It must be resumed (or created) after a user gesture on the page.'); } };
  const goOn = (ctx) => ask(ctx, (n) => A('resume', ctx._.id, n)).then(() => {
    become(ctx, 'running');
    for (const [yes] of (ctx._.hopes || []).splice(0)) yes();
  });
  // Starting a source starts a context that was only waiting to be allowed to.
  const wake = (ctx) => { const c = ctx._; if (!c.offline && c.state === 'suspended' && !c.held && !c.asked.size) { if (A('allowed')) goOn(ctx).catch(() => {}); else warn(); } };
  attr(AudioContext, { baseLatency() { return this._.latency; }, outputLatency() { return this._.state === 'running' ? A('behind', this._.id)[0] / this._.rate : 0; } });
  handlerProp(AudioContext, ['error']);
  const sinkOf = (v) => { if (typeof v === 'object' && v !== null) { oneOf(v.type, ['none']); return null; } return `${v}`; };
  if (g.isSecureContext) {
    Object.defineProperties(AudioContext.prototype, Object.getOwnPropertyDescriptors({
      get sinkId() { const s = this._.sink; if (s !== null) return s; return this._.info || (this._.info = make(AudioSinkInfo)); },
      get playbackStats() { return this._.stats || (this._.stats = make(AudioPlaybackStats, this)); },
      setSinkId(v) {
        let sink;
        try { need(arguments, 1, 'setSinkId'); sink = sinkOf(v); } catch (e) { return Promise.reject(e); }
        if (this._.state === 'closed') return Promise.reject(new DOMException('the context is closed', 'InvalidStateError'));
        if (sink === this._.sink) return Promise.resolve();
        if (sink && !A('sinks').includes(sink)) return Promise.reject(new DOMException('there is no such device', 'NotFoundError'));
        return ask(this, (n) => A('sink', this._.id, n, sink), 'sink').then(() => {
          this._.sink = sink; this._.info = null;
          // It stops for a moment to go over to the other.
          const on = this._.state === 'running';
          if (on) become(this, 'suspended');
          inner.addTimer(() => { dispatch(this, new Event('sinkchange')); if (on && !this._.held) become(this, 'running'); }, 0, [], false);
        });
      },
    }));
    handlerProp(AudioContext, ['sinkchange']);
  }
  class AudioPlaybackStats {
    constructor(ctx) { if (!making) illegal(); def(this, '_', { ctx, low: Infinity, high: 0, sum: 0, n: 0 }); }
    resetLatency() { Object.assign(this._, { low: Infinity, high: 0, sum: 0, n: 0, last: null }); }
    toJSON() { const out = {}; for (const k of ['underrunDuration', 'underrunEvents', 'totalDuration', 'averageLatency', 'minimumLatency', 'maximumLatency']) out[k] = this[k]; return out; }
  }
  // A script that looks twice without letting go sees the same.
  const stats = (s) => {
    const _ = s._, { id, rate, state } = _.ctx._;
    if (_.last) return _.last;
    const [behind, gaps, lost] = A('behind', id), v = behind / rate, t = _.ctx.currentTime;
    if (state === 'running' && t > 0) { _.low = Math.min(_.low, v); _.high = Math.max(_.high, v); _.sum += v; _.n++; }
    Promise.resolve().then(() => { _.last = null; });
    return _.last = { gaps, lost: lost / rate, t: t + lost / rate, low: _.n ? _.low : 0, high: _.high, mean: _.n ? Math.min(Math.max(_.sum / _.n, _.low), _.high) : 0 };
  };
  attr(AudioPlaybackStats, {
    underrunDuration() { return stats(this).lost; }, underrunEvents() { return stats(this).gaps; }, totalDuration() { return stats(this).t; },
    averageLatency() { return stats(this).mean; }, minimumLatency() { return stats(this).low; }, maximumLatency() { return stats(this).high; },
  });

  class OfflineAudioCompletionEvent extends Event {
    constructor(type, init) {
      need(arguments, 2, 'OfflineAudioCompletionEvent');
      init = dict(init);
      if (!(init.renderedBuffer instanceof AudioBuffer)) throw new TypeError('renderedBuffer is required');
      super(type, init);
      def(this, '_', { renderedBuffer: init.renderedBuffer });
    }
  }
  own(OfflineAudioCompletionEvent, ['renderedBuffer']);
  class OfflineAudioContext extends BaseAudioContext {
    constructor(options, length, rate) {
      let n, hint;
      if (arguments.length === 1) {
        need(arguments, 1, 'OfflineAudioContext');
        if (typeof options !== 'object' && options !== undefined) throw new TypeError('the options must be an object');
        const o = dict(options);
        if (o.sampleRate === undefined) throw new TypeError('sampleRate is required');
        n = o.numberOfChannels === undefined ? 1 : ulong(o.numberOfChannels); length = o.length === undefined || o.length === null ? null : ulong(o.length); rate = float(o.sampleRate); hint = o.renderSizeHint;
      } else {
        need(arguments, 3, 'OfflineAudioContext');
        n = ulong(options); length = ulong(length); rate = float(rate);
      }
      inRange(n, 1, CHANNELS, 'the number of channels');
      if (length === 0) fail('NotSupportedError', 'the number of frames must be more than 0');
      inRange(rate, ...RATES, 'the sample rate');
      const q = quantum(hint, rate);
      super(...ready(true, n, length, rate, q, [])); making = false;
      // `due` is what was asked for and is not there yet, `until` how far that goes in all.
      Object.assign(this._, { length, channels: n, due: [], until: 0, going: false, stops: new Map() });
      gone.register(this, ['end', this._.id]);
      known.set(this._.id, new WeakRef(this));
    }
    startRendering(size) {
      const _ = this._, left = (_.length === null ? Infinity : _.length) - _.until;
      try {
        if (size !== undefined) size = Math.ceil(inRange(ulong(size), 1, 2 ** 32 - 1, 'the number of frames') / _.q) * _.q;
        if (_.state === 'closed' || left <= 0) fail('InvalidStateError', 'there is nothing left to render');
        size = Math.min(left, size || (_.length === null ? _.q : left));
        if (size * _.channels > 1 << 28) fail('NotSupportedError', 'this is too long to be kept');
      } catch (e) { return Promise.reject(e); }
      _.until += size;
      contexts.set(_.id, this);
      return new Promise((yes, no) => { _.due.push({ until: _.until, yes, no }); render(this); });
    }
    close() {
      const _ = this._, over = (what, kind) => new DOMException(what, kind);
      if (_.state === 'closed') return Promise.reject(over('the context is closed', 'InvalidStateError'));
      _.last = A('frame', _.id);
      A('end', _.id);
      become(this, 'closed');
      for (const d of _.due.splice(0)) d.no(over('the context was closed', 'AbortError'));
      for (const [, f] of _.stops) f.no(over('the context was closed', 'InvalidStateError'));
      _.stops.clear(); _.playing.clear(); _.scripts.clear();
      rest(this);
      return Promise.resolve();
    }
    suspend(t) {
      const _ = this._;
      try {
        need(arguments, 1, 'suspend');
        t = double(t);
        if (t < 0) fail('InvalidStateError', 'a time cannot be negative');
        const frame = Math.ceil(t * _.rate / _.q - 1e-9) * _.q;
        if (_.state === 'closed') fail('InvalidStateError', 'it is done');
        if (_.length !== null && frame >= _.length) fail('InvalidStateError', 'this is after the end');
        if (frame < A('frame', _.id) || _.going && _.state === 'running' && frame === A('frame', _.id)) fail('InvalidStateError', 'this is over already');
        if (_.stops.has(frame)) fail('InvalidStateError', 'it stops there already');
        return new Promise((yes, no) => { _.stops.set(frame, { yes, no }); A('stopAt', _.id, frame); });
      } catch (e) { return Promise.reject(e); }
    }
    resume() {
      const _ = this._;
      if (!_.going || _.state !== 'suspended') return Promise.reject(new DOMException(_.state === 'closed' ? 'it is done' : 'it is not stopped', 'InvalidStateError'));
      become(this, 'running');
      A('render', _.id, _.due[0].until);
      return Promise.resolve();
    }
  }
  const render = (ctx) => { const _ = ctx._; if (!_.going && _.due.length) { _.going = true; become(ctx, 'running'); A('render', _.id, _.due[0].until); } };
  own(OfflineAudioContext, ['length']);
  handlerProp(OfflineAudioContext, ['complete']);

  // ---------------------------------------------------------------- what comes of it all
  const HEARD = {
    ended(ctx, id) { const n = ctx._.playing.get(id); ctx._.playing.delete(id); if (n) dispatch(n, new Event('ended')); },
    script(ctx, [id, when], list) { const n = ctx._.scripts.get(id); if (n) scripted(n, when, list); },
    done(ctx, n) { answer(ctx, n, true); },
    decoded(ctx, [n, ok], list) { answer(ctx, n, ok, list); rest(ctx); },
    paused(ctx, frame) { const f = ctx._.stops.get(frame); ctx._.stops.delete(frame); become(ctx, 'suspended'); if (f) f.yes(); },
    rendered(ctx, n, list) {
      const renderedBuffer = bufferOf(list, ctx._.rate), _ = ctx._;
      _.going = false;
      // (Which may ask for more.)
      _.due.shift().yes(renderedBuffer);
      render(ctx);
      if (_.state === 'closed') return;
      if (_.until !== _.length || _.due.length) return rest(ctx);
      become(ctx, 'closed');
      inner.addTimer(() => { dispatch(ctx, new OfflineAudioCompletionEvent('complete', { renderedBuffer })); rest(ctx); }, 0, [], false);
    },
    failed(ctx, why) { console.warn('The sound device could not be used: ' + why); dispatch(ctx, new Event('error')); },
    broke(ctx, [id, text]) { const n = ctx._.worklets.get(id); if (n) n(text); },
    world(ctx, text, list) { if (made.worldSays) made.worldSays(ctx, text, list); },
  };
  // An offline context that is done, a closed one, or one that only decoded, needs nobody to hold on to it.
  const rest = (ctx) => { if ((ctx._.offline || ctx._.state === 'closed') && !ctx._.asked.size && !(ctx._.due || []).length) contexts.delete(ctx._.id); };
  // The document it was made in is gone.
  inner.endSound = (ctx) => {
    const _ = ctx._;
    _.gone = true;
    if (_.state === 'closed') return;
    _.last = A('frame', _.id); _.state = 'closed';
    A('end', _.id); contexts.delete(_.id);
    _.playing.clear(); _.scripts.clear();
  };
  inner.audioSays = (id, text, list) => {
    const ctx = contexts.get(id) || known.get(id)?.deref(), [kind, what] = JSON.parse(text);
    if (ctx) HEARD[kind](ctx, what, list);
  };

  // ---------------------------------------------------------------- sound from and to elsewhere
  class MediaElementAudioSourceNode extends AudioNode {
    constructor(ctx, options) {
      need(arguments, 2, 'MediaElementAudioSourceNode');
      const [o] = begin(arguments, ctx, options, 'MediaElementAudioSourceNode');
      if (!(ctx instanceof AudioContext)) throw new TypeError('an AudioContext is needed');
      const el = o.mediaElement;
      if (!(el instanceof g.HTMLMediaElement)) throw new TypeError('mediaElement must be an HTMLMediaElement');
      if (el._tapped) fail('InvalidStateError', 'the element has such a node already');
      super(...ready(ctx, 'stream', { inputs: 0 })); making = false;
      def(el, '_tapped', this);
      this._.mediaElement = el;
      if (inner.tapped) inner.tapped(el, this);
    }
  }
  own(MediaElementAudioSourceNode, ['mediaElement']);
  class MediaStreamAudioSourceNode extends AudioNode {
    constructor(ctx, options) {
      need(arguments, 2, 'MediaStreamAudioSourceNode');
      const [o] = begin(arguments, ctx, options, 'MediaStreamAudioSourceNode');
      if (!(ctx instanceof AudioContext)) throw new TypeError('an AudioContext is needed');
      const s = o.mediaStream;
      if (!(s instanceof g.MediaStream)) throw new TypeError('mediaStream must be a MediaStream');
      const track = s.getAudioTracks().sort((a, b) => (a.id < b.id ? -1 : 1))[0];
      if (!track) fail('InvalidStateError', 'the stream has no track with sound');
      super(...ready(ctx, 'stream', { inputs: 0 })); making = false;
      this._.mediaStream = s;
      hears(this, track);
    }
  }
  own(MediaStreamAudioSourceNode, ['mediaStream']);
  function hears(node, track) {
    const ctx = node._.ctx;
    node._.track = track;
    if (track._source) A('hear', ctx._.id, node._.id, track._source);
    if (track._on) track._on((on) => act(node, 'mute', !on));
    contexts.set(ctx._.id, ctx);
  }
  class MediaStreamTrackAudioSourceNode extends AudioNode {
    constructor(ctx, options) {
      need(arguments, 2, 'MediaStreamTrackAudioSourceNode');
      const [o] = begin(arguments, ctx, options, 'MediaStreamTrackAudioSourceNode'), track = o.mediaStreamTrack;
      if (!(ctx instanceof AudioContext)) throw new TypeError('an AudioContext is needed');
      if (!(track instanceof g.MediaStreamTrack)) throw new TypeError('mediaStreamTrack must be a MediaStreamTrack');
      if (track.kind !== 'audio') fail('InvalidStateError', 'there is no sound in this track');
      super(...ready(ctx, 'stream', { inputs: 0 })); making = false;
      hears(this, track);
    }
  }
  class MediaStreamAudioDestinationNode extends AudioNode {
    constructor(ctx, options) {
      const [, ch] = begin(arguments, ctx, options, 'MediaStreamAudioDestinationNode');
      if (!(ctx instanceof AudioContext)) throw new TypeError('an AudioContext is needed');
      super(...ready(ctx, 'sink', { outputs: 0, mode: 2 })); making = false;
      channels(this, ch);
      // What goes in here comes out of a track, which other contexts can hear.
      this._.stream = new g.MediaStream([inner.trackOf('audio', A('pipe', ctx._.id, this._.id))]);
    }
  }
  own(MediaStreamAudioDestinationNode, ['stream']);

  shown(AudioBuffer, AudioParam, AudioNode, AudioScheduledSourceNode, AudioBufferSourceNode, OscillatorNode, BiquadFilterNode, IIRFilterNode, PannerNode, AnalyserNode, AudioListener, BaseAudioContext, AudioContext, OfflineAudioContext, AudioPlaybackStats, AudioSinkInfo);
  Object.assign(made, { BaseAudioContext, AudioContext, OfflineAudioContext, OfflineAudioCompletionEvent, AudioBuffer, AudioNode, AudioParam, AudioScheduledSourceNode, AnalyserNode, AudioBufferSourceNode, AudioDestinationNode, AudioListener,
    AudioProcessingEvent, BiquadFilterNode, ChannelMergerNode, ChannelSplitterNode, ConstantSourceNode, ConvolverNode, DelayNode, DynamicsCompressorNode, GainNode, IIRFilterNode, MediaElementAudioSourceNode, MediaStreamAudioDestinationNode,
    MediaStreamAudioSourceNode, MediaStreamTrackAudioSourceNode, OscillatorNode, PannerNode, PeriodicWave, ScriptProcessorNode, StereoPannerNode, WaveShaperNode, AudioSinkInfo, AudioPlaybackStats });
  // AudioWorklet is a file of its own, which needs these.
  N.audioWorklet()(g, inner, made, { A, AudioNode, BaseAudioContext, ask, answer, begin, channels, ready, done() { making = false; }, make, dict, seq, float, double, ulong, oneOf, fail, need, attr, shown, paramOf, contexts, inRange });
});
