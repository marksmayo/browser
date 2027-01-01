// AudioWorklet as the page sees it (https://webaudio.github.io/web-audio-api/#audioworklet). The
// processors live on the thread of the sound, in a world of their own (see audio-world.js).
(function (g, inner, made, tools) {
  'use strict';
  const { N, def, dispatch, handlerProp, ErrorEvent } = inner;
  const { A, AudioNode, BaseAudioContext, ask, answer, begin, channels, ready, done, make, dict, seq, float, double, ulong, oneOf, fail, need, attr, shown, contexts, inRange } = tools;
  const MOST = 3.4028234663852886e38;

  class Worklet {
    constructor(ctx) { if (ctx === undefined) throw new TypeError('Illegal constructor'); def(this, '_', { ctx }); }
    addModule(address, options) {
      const ctx = this._.ctx;
      try {
        need(arguments, 1, 'addModule');
        const o = dict(options), credentials = o.credentials === undefined ? 'same-origin' : oneOf(o.credentials, ['omit', 'same-origin', 'include']);
        const url = inner.resolve(`${address}`);
        if (url === null) fail('SyntaxError', 'not an address: ' + address);
        if (!inner.cspAsk('script-url', url, null, true)) fail('AbortError', 'the policy of the page does not allow this script');
        // Its end of the port goes along with the first module.
        const other = this._.other, sent = other ? inner.pack([other], [other]) : [];
        this._.other = null;
        return ask(ctx, (n) => { A('world', ctx._.id, n, url, credentials, ...sent); });
      } catch (e) { return Promise.reject(e); }
    }
  }
  class AudioWorklet extends Worklet {
    constructor(ctx) { super(ctx); const pair = new g.MessageChannel(); this._.port = pair.port1; this._.other = pair.port2; }
  }
  attr(AudioWorklet, { port() { return this._.port; } });
  Object.defineProperty(BaseAudioContext.prototype, 'audioWorklet', { get() { return this._.worklet || (this._.worklet = new AudioWorklet(this)); }, enumerable: true, configurable: true });

  class AudioParamMap {
    constructor(map) { if (!(map instanceof Map)) throw new TypeError('Illegal constructor'); def(this, '_', map); }
    get size() { return this._.size; }
    entries() { return this._.entries(); }
    keys() { return this._.keys(); }
    values() { return this._.values(); }
    get(k) { return this._.get(`${k}`); }
    has(k) { return this._.has(`${k}`); }
    forEach(f, self) { for (const [k, v] of this._) f.call(self, v, k, this); }
  }
  def(AudioParamMap.prototype, Symbol.iterator, AudioParamMap.prototype.entries);

  class AudioWorkletNode extends AudioNode {
    constructor(ctx, name, options) {
      need(arguments, 2, 'AudioWorkletNode');
      const [o, ch] = begin(arguments, ctx, options, 'AudioWorkletNode');
      name = `${name}`;
      const ins = o.numberOfInputs === undefined ? 1 : ulong(o.numberOfInputs), outs = o.numberOfOutputs === undefined ? 1 : ulong(o.numberOfOutputs);
      const counts = o.outputChannelCount === undefined ? null : seq(o.outputChannelCount, ulong);
      const data = o.parameterData === undefined ? {} : Object.fromEntries(Object.entries(dict(o.parameterData)).map(([k, v]) => [k, double(v)]));
      if (o.processorOptions !== undefined && (o.processorOptions === null || !/^(object|function)$/.test(typeof o.processorOptions))) throw new TypeError('processorOptions must be an object');
      const spec = ctx._.worlds.get(name);
      if (!spec) fail('InvalidStateError', `there is no processor called '${name}' in the worklet of this context`);
      if (ins === 0 && outs === 0) fail('NotSupportedError', 'there must be an input or an output');
      if (ins > 65535 || outs > 65535) fail('NotSupportedError', 'this many inputs or outputs cannot be had');
      if (counts) {
        for (const n of counts) inRange(n, 1, 32, 'the number of channels of an output');
        if (counts.length !== outs) fail('IndexSizeError', 'outputChannelCount must have a number for each output');
      }
      const params = {}, values = {};
      for (const [k, first, min, max, slow] of spec) { params[k] = [first, min, max, slow]; if (Object.hasOwn(data, k)) values[k] = Math.fround(data[k]); }
      const pair = new g.MessageChannel();
      // The processor is told of its options as they were given, and no others.
      const said = { numberOfInputs: ins, numberOfOutputs: outs, processorOptions: o.processorOptions };
      for (const [k, v] of [['outputChannelCount', counts], ['parameterData', o.parameterData === undefined ? null : data], ['channelCount', ch.channelCount], ['channelCountMode', ch.channelCountMode], ['channelInterpretation', ch.channelInterpretation]]) if (v !== null && v !== undefined) said[k] = v;
      if (o.processorOptions === undefined) delete said.processorOptions;
      const sent = inner.pack([said, pair.port2], [pair.port2]);
      super(...ready(ctx, 'none', { inputs: ins, outputs: outs, params, values })); done();
      Object.assign(this._, { parameters: make(AudioParamMap, new Map(Object.entries(this._.params))), port: pair.port1 });
      // Whoever still listens hears of it if the processor breaks.
      const self = new WeakRef(this);
      ctx._.worklets.set(this._.id, (why) => { const n = self.deref(), [message, filename, lineno, colno] = why.split('\0'); if (n) dispatch(n, new ErrorEvent('processorerror', { message, filename, lineno: +lineno || 0, colno: +colno || 0 })); });
      A('processor', ctx._.id, this._.id, name, new Float64Array(counts || []).buffer, JSON.stringify(spec.map((s) => s[0])), ...sent);
      channels(this, ch);
    }
  }
  attr(AudioWorkletNode, { parameters() { return this._.parameters; }, port() { return this._.port; } });
  handlerProp(AudioWorkletNode, ['processorerror']);

  made.worldSays = (ctx, text, list) => {
    const [what, ...more] = JSON.parse(text);
    if (what === 'registered') { ctx._.worlds.set(more[0], more[1].map(([k, first, min, max, slow]) => [k, first === null ? 0 : first, min === null ? -MOST : min, max === null ? MOST : max, slow])); return; }
    A('owe', -1);
    if (what === 'loaded') answer(ctx, more[0], true); else {
      let e;
      try { e = inner.unpack(more[1], list)[0]; } catch (x) { e = new DOMException('the module could not be loaded', 'AbortError'); }
      answer(ctx, more[0], false, e);
    }
    if (ctx._.offline && !ctx._.asked.size) contexts.delete(ctx._.id);
  };
  shown(Worklet, AudioWorklet, AudioParamMap, AudioWorkletNode);
  Object.assign(made, { Worklet, AudioWorklet, AudioParamMap, AudioWorkletNode });
});
