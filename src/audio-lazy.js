// Web Audio's names. What is behind them (audio.js) is read the first time a page asks for one.
(function (g) {
  'use strict';
  const inner = g.__inner;
  const names = ['BaseAudioContext', 'AudioContext', 'OfflineAudioContext', 'OfflineAudioCompletionEvent', 'AudioBuffer', 'AudioNode', 'AudioParam', 'AudioParamMap', 'AudioScheduledSourceNode', 'AnalyserNode', 'AudioBufferSourceNode',
    'AudioDestinationNode', 'AudioListener', 'AudioProcessingEvent', 'BiquadFilterNode', 'ChannelMergerNode', 'ChannelSplitterNode', 'ConstantSourceNode', 'ConvolverNode', 'DelayNode', 'DynamicsCompressorNode', 'GainNode', 'IIRFilterNode',
    'MediaElementAudioSourceNode', 'MediaStreamAudioDestinationNode', 'MediaStreamAudioSourceNode', 'MediaStreamTrackAudioSourceNode', 'OscillatorNode', 'PannerNode', 'PeriodicWave', 'ScriptProcessorNode', 'StereoPannerNode', 'WaveShaperNode', 'AudioSinkInfo',
    ...(g.isSecureContext ? ['Worklet', 'AudioWorklet', 'AudioWorkletNode', 'AudioPlaybackStats'] : [])];
  let made = null;
  const all = () => {
    if (!made) {
      made = {};
      inner.N.audioLoad()(g, inner, made);
      for (const k of names) {
        Object.defineProperty(made[k].prototype, Symbol.toStringTag, { value: k, configurable: true });
        const d = Object.getOwnPropertyDescriptor(g, k);
        if (d && d.get) inner.def(g, k, made[k]);
      }
    }
    return made;
  };
  inner.audio = all;
  g.__beWorklet = () => inner.N.audioWorld()(g, inner);
  for (const k of names) {
    const d = { configurable: true, enumerable: false, get() { return all()[k]; }, set(v) { inner.def(this, k, v); } };
    Object.defineProperty(g, k, d);
    inner.platform.push([k, d]);
  }
})(globalThis);
