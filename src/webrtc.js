// WebRTC: peer connections, their descriptions and candidates, and data channels (W3C "WebRTC:
// Real-Time Communication in Browsers"; JSEP, RFC 9429). The network side is in src/rtc/: each
// connection that sets a local description gets a thread there, which this file gives orders to
// and hears from as a WebSocket does. Audio and video are not carried: a transceiver is offered
// and answered as a medium that is turned down, and nothing here pretends to have a camera.
// This file is read only when a page first asks for one of its names (see webrtc-lazy.js).
// What it is worth is a function, which that file calls with what it needs of the platform.
(function (g, inner, made) {
  'use strict';
  const { N, def, addTimer, dispatch, handlerProp, EventTarget, Event, MessageEvent, Blob, sockets } = inner;
  const fail = (name, msg) => { throw new DOMException(msg || name, name); };
  const ask = (op, a, b, c) => JSON.parse(N.rtc(op, a === undefined ? '' : a, b === undefined ? '' : String(b), c === undefined ? '' : c));
  const later = (f) => addTimer(f, 0, [], false);
  const fire = (target, type) => dispatch(target, new Event(type));
  const illegal = () => { throw new TypeError('Illegal constructor'); };
  let making = false;
  const make = (cls, ...args) => { making = true; try { return new cls(...args); } finally { making = false; } };
  // Read-only attributes, as getters on the prototype.
  const attrs = (cls, map) => { for (const k of Object.keys(map)) Object.defineProperty(cls.prototype, k, { get: map[k], enumerable: true, configurable: true }); };
  const slots = (cls, names) => attrs(cls, Object.fromEntries(names.map((k) => [k, function () { return this['_' + k]; }])));
  // ---------------------------------------------------------------- what scripts hand over, as Web IDL reads it
  const text = (v) => `${v}`;
  const usv = (v) => text(v).toWellFormed();
  const oneOf = (v, list, what) => { v = text(v); if (!list.includes(v)) throw new TypeError(`'${v}' is not a valid ${what}`); return v; };
  const dict = (v, what) => { if (v === undefined || v === null) return {}; if (typeof v !== 'object' && typeof v !== 'function') throw new TypeError(what + ' must be an object'); return v; };
  const seq = (v, what) => { if (v === null || (typeof v !== 'object' && typeof v !== 'function') || typeof v[Symbol.iterator] !== 'function') throw new TypeError(what + ' must be a sequence'); return Array.from(v); };
  const whole = (v, lo, hi, what) => { const n = Number(v); if (!Number.isFinite(n) || Math.trunc(n) < lo || Math.trunc(n) > hi) throw new TypeError(what + ' is out of range'); return Math.trunc(n) + 0; };
  const short = (v) => { const n = Math.trunc(Number(v)); return Number.isFinite(n) ? ((n % 65536) + 65536) % 65536 : 0; };
  const utf8 = (s) => new Uint8Array(N.utf8(s));
  const random = (n) => new Uint8Array(N.bytes(N.random(n)));
  const letters = (n) => { const set = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789'; let out = ''; for (const b of random(n)) out += set[b % 62]; return out; };
  const rejected = (f) => function (...a) { try { return f.apply(this, a); } catch (e) { return Promise.reject(e); } };
  // The old way of calling: with functions to be told how it went.
  const told = (p, ok, bad) => {
    if (typeof ok !== 'function' || typeof bad !== 'function') return Promise.reject(new TypeError('the callbacks must be functions'));
    return p.then((v) => { ok(v); }, (e) => { bad(e); });
  };
  // ---------------------------------------------------------------- errors
  const DETAILS = ['data-channel-failure', 'dtls-failure', 'fingerprint-failure', 'sctp-failure', 'sdp-syntax-error', 'hardware-encoder-not-available', 'hardware-encoder-error'];
  class RTCError extends DOMException {
    constructor(init, message) {
      if (arguments.length === 0) throw new TypeError('RTCError needs to be told what kind of error it is');
      init = dict(init, 'the error');
      if (init.errorDetail === undefined) throw new TypeError('errorDetail is required');
      const detail = oneOf(init.errorDetail, DETAILS, 'kind of error');
      super(message === undefined ? '' : text(message), 'OperationError');
      const n = (k) => (init[k] === undefined || init[k] === null ? null : Number(init[k]));
      def(this, '_d', { errorDetail: detail, sdpLineNumber: n('sdpLineNumber'), sctpCauseCode: n('sctpCauseCode'), receivedAlert: n('receivedAlert'), sentAlert: n('sentAlert') });
    }
  }
  attrs(RTCError, Object.fromEntries(['errorDetail', 'sdpLineNumber', 'sctpCauseCode', 'receivedAlert', 'sentAlert'].map((k) => [k, function () { return this._d[k]; }])));
  class RTCErrorEvent extends Event {
    constructor(type, init) {
      if (arguments.length < 2) throw new TypeError('RTCErrorEvent needs a type and an error');
      init = dict(init, 'the event');
      if (!(init.error instanceof RTCError)) throw new TypeError('error must be an RTCError');
      super(type, init);
      def(this, '_error', init.error);
    }
  }
  slots(RTCErrorEvent, ['error']);
  // ---------------------------------------------------------------- descriptions and candidates
  const TYPES = ['offer', 'pranswer', 'answer', 'rollback'];
  class RTCSessionDescription {
    constructor(init) {
      if (arguments.length === 0) throw new TypeError('RTCSessionDescription needs a description');
      init = dict(init, 'the description');
      if (init.type === undefined) throw new TypeError('type is required');
      def(this, '_type', oneOf(init.type, TYPES, 'type of description'));
      def(this, '_sdp', init.sdp === undefined ? '' : text(init.sdp));
    }
    toJSON() { return { type: this._type, sdp: this._sdp }; }
  }
  slots(RTCSessionDescription, ['type', 'sdp']);
  const CANDIDATE = ['foundation', 'component', 'priority', 'address', 'protocol', 'port', 'type', 'tcpType', 'relatedAddress', 'relatedPort'];
  // Some hand over the whole line of the description.
  const bare = (line) => (line.startsWith('a=candidate:') ? line.slice(2) : line);
  class RTCIceCandidate {
    constructor(init) {
      init = dict(init, 'the candidate');
      const orNull = (v, f) => (v === undefined || v === null ? null : f(v));
      const c = { candidate: init.candidate === undefined ? '' : text(init.candidate), relayProtocol: orNull(init.relayProtocol, (v) => oneOf(v, ['udp', 'tcp', 'tls'], 'protocol of a relay')), sdpMLineIndex: orNull(init.sdpMLineIndex, short), sdpMid: orNull(init.sdpMid, text), url: orNull(init.url, text), usernameFragment: orNull(init.usernameFragment, text) };
      if (c.sdpMid === null && c.sdpMLineIndex === null) throw new TypeError('a candidate needs sdpMid or sdpMLineIndex');
      const read = c.candidate === '' ? null : ask('candidate', c.candidate);
      for (const k of CANDIDATE) c[k] = read ? read[k] : null;
      def(this, '_c', c);
    }
    toJSON() { const c = this._c; return { candidate: c.candidate, sdpMid: c.sdpMid, sdpMLineIndex: c.sdpMLineIndex, usernameFragment: c.usernameFragment }; }
  }
  attrs(RTCIceCandidate, Object.fromEntries(['candidate', 'sdpMid', 'sdpMLineIndex', ...CANDIDATE, 'usernameFragment', 'relayProtocol', 'url'].map((k) => [k, function () { return this._c[k]; }])));
  // ---------------------------------------------------------------- events
  class RTCPeerConnectionIceEvent extends Event {
    constructor(type, init) {
      if (arguments.length === 0) throw new TypeError('RTCPeerConnectionIceEvent needs a type');
      init = dict(init, 'the event');
      const c = init.candidate === undefined ? null : init.candidate;
      if (c !== null && !(c instanceof RTCIceCandidate)) throw new TypeError('candidate must be an RTCIceCandidate');
      super(type, init);
      def(this, '_candidate', c); def(this, '_url', init.url === undefined || init.url === null ? null : text(init.url));
    }
  }
  slots(RTCPeerConnectionIceEvent, ['candidate', 'url']);
  class RTCPeerConnectionIceErrorEvent extends Event {
    constructor(type, init) {
      if (arguments.length < 2) throw new TypeError('RTCPeerConnectionIceErrorEvent needs a type and an error');
      init = dict(init, 'the event');
      if (init.errorCode === undefined) throw new TypeError('errorCode is required');
      super(type, init);
      def(this, '_address', init.address === undefined || init.address === null ? null : text(init.address)); def(this, '_port', init.port === undefined || init.port === null ? null : short(init.port));
      def(this, '_url', init.url === undefined ? '' : text(init.url)); def(this, '_errorCode', short(init.errorCode)); def(this, '_errorText', init.errorText === undefined ? '' : text(init.errorText));
    }
  }
  slots(RTCPeerConnectionIceErrorEvent, ['address', 'port', 'url', 'errorCode', 'errorText']);
  class RTCDataChannelEvent extends Event {
    constructor(type, init) {
      if (arguments.length < 2) throw new TypeError('RTCDataChannelEvent needs a type and a channel');
      init = dict(init, 'the event');
      if (!(init.channel instanceof RTCDataChannel)) throw new TypeError('channel must be an RTCDataChannel');
      super(type, init);
      def(this, '_channel', init.channel);
    }
  }
  slots(RTCDataChannelEvent, ['channel']);
  class RTCTrackEvent extends Event {
    constructor(type, init) {
      if (arguments.length < 2) throw new TypeError('RTCTrackEvent needs a type and a track');
      init = dict(init, 'the event');
      if (!(init.receiver instanceof RTCRtpReceiver)) throw new TypeError('receiver must be an RTCRtpReceiver');
      const streams = init.streams === undefined ? [] : seq(init.streams, 'streams');
      if (!(init.track instanceof MediaStreamTrack)) throw new TypeError('track must be a MediaStreamTrack');
      if (!(init.transceiver instanceof RTCRtpTransceiver)) throw new TypeError('transceiver must be an RTCRtpTransceiver');
      for (const s of streams) if (!(s instanceof MediaStream)) throw new TypeError('streams must be MediaStreams');
      super(type, init);
      def(this, '_receiver', init.receiver); def(this, '_track', init.track); def(this, '_streams', Object.freeze(streams)); def(this, '_transceiver', init.transceiver);
    }
  }
  slots(RTCTrackEvent, ['receiver', 'track', 'streams', 'transceiver']);
  // ---------------------------------------------------------------- media: the objects, with nothing behind them
  const uuid = () => { const h = Array.from(random(16), (b) => (b + 256).toString(16).slice(1)).join(''); return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`; };
  class MediaStreamTrack extends EventTarget {
    // `from` is where its sound comes from, which its copies share: the last to stop lets it go.
    constructor(kind, from) { if (!making) illegal(); super(); def(this, '_kind', kind); def(this, '_id', uuid()); def(this, '_state', 'live'); def(this, '_muted', !from); def(this, '_from', from || null); def(this, '_enabled', true); def(this, '_ears', []); this.contentHint = ''; if (from) from.tracks.add(this); }
    get enabled() { return this._enabled; }
    set enabled(v) { this._enabled = !!v; this._tell(); }
    get _source() { return this._from && this._state === 'live' ? this._from.id : 0; }
    _on(f) { this._ears.push(f); f(this._enabled); }
    _tell() { for (const f of this._ears) f(this._enabled && this._state === 'live'); }
    get kind() { return this._kind; }
    get id() { return this._id; }
    get label() { return this._from ? this._from.label : ''; }
    get muted() { return this._muted; }
    get readyState() { return this._state; }
    clone() { const t = make(MediaStreamTrack, this._kind, this._from); t._state = this._state; t._muted = this._muted; t.enabled = this.enabled; return t; }
    stop() {
      if (this._state === 'ended') return;
      this._state = 'ended';
      this._tell();
      const from = this._from;
      if (from) { from.tracks.delete(this); if (!from.tracks.size) { sources.delete(from.id); N.audio('drop', from.id); } }
    }
    getCapabilities() { return this._from && this._from.device !== undefined ? { deviceId: this._from.device, groupId: '', channelCount: { min: 1, max: 1 }, sampleRate: { min: 48000, max: 48000 }, sampleSize: { min: 16, max: 16 }, echoCancellation: [false], noiseSuppression: [false], autoGainControl: [false] } : {}; }
    getConstraints() { return this._from && this._from.asked ? this._from.asked : {}; }
    getSettings() { return this._from && this._from.device !== undefined ? { deviceId: this._from.device, groupId: '', channelCount: 1, sampleRate: 48000, sampleSize: 16, latency: 0.01, echoCancellation: false, noiseSuppression: false, autoGainControl: false } : {}; }
    applyConstraints() { return Promise.resolve(); }
  }
  handlerProp(MediaStreamTrack, ['mute', 'unmute', 'ended']);
  class MediaStreamTrackEvent extends Event {
    constructor(type, init) {
      if (arguments.length < 2) throw new TypeError('MediaStreamTrackEvent needs a type and a track');
      init = dict(init, 'the event');
      if (!(init.track instanceof MediaStreamTrack)) throw new TypeError('track must be a MediaStreamTrack');
      super(type, init);
      def(this, '_track', init.track);
    }
  }
  slots(MediaStreamTrackEvent, ['track']);
  class MediaStream extends EventTarget {
    constructor(from) {
      super();
      def(this, '_id', uuid()); def(this, '_tracks', []);
      if (from instanceof MediaStream) this._tracks.push(...from._tracks);
      else if (from !== undefined) for (const t of seq(from, 'tracks')) { if (!(t instanceof MediaStreamTrack)) throw new TypeError('a stream is made of tracks'); if (!this._tracks.includes(t)) this._tracks.push(t); }
    }
    get id() { return this._id; }
    get active() { return this._tracks.some((t) => t._state === 'live'); }
    getTracks() { return this._tracks.slice(); }
    getAudioTracks() { return this._tracks.filter((t) => t._kind === 'audio'); }
    getVideoTracks() { return this._tracks.filter((t) => t._kind === 'video'); }
    getTrackById(id) { return this._tracks.find((t) => t._id === text(id)) || null; }
    addTrack(t) { if (!(t instanceof MediaStreamTrack)) throw new TypeError('not a track'); if (!this._tracks.includes(t)) this._tracks.push(t); }
    removeTrack(t) { if (!(t instanceof MediaStreamTrack)) throw new TypeError('not a track'); const i = this._tracks.indexOf(t); if (i >= 0) this._tracks.splice(i, 1); }
    clone() { return new MediaStream(this._tracks.map((t) => t.clone())); }
  }
  handlerProp(MediaStream, ['addtrack', 'removetrack']);
  // ---------------------------------------------------------------- the microphone
  // Where the sound of tracks comes from, by number, and those who wait to be let listen.
  const sources = new Map(), waiting = new Map();
  let asked = 0;
  inner.trackOf = (kind, id, more) => { const from = Object.assign({ id, label: 'MediaStreamAudioDestinationNode', tracks: new Set() }, more); sources.set(id, from); return make(MediaStreamTrack, kind, from); };
  inner.micSays = (_, message) => {
    const [kind, what] = JSON.parse(message);
    if (kind === 'heard') { const f = waiting.get(what[0]); waiting.delete(what[0]); if (f) f(what); return; }
    // The device is gone.
    const from = sources.get(what);
    if (from) for (const t of [...from.tracks]) { t.stop(); fire(t, 'ended'); }
  };
  class MediaDeviceInfo {
    constructor(d) { if (!making) illegal(); def(this, '_d', d); }
    get deviceId() { return this._d.id; }
    get kind() { return this._d.kind; }
    get label() { return this._d.label; }
    get groupId() { return ''; }
    toJSON() { return { deviceId: this.deviceId, kind: this.kind, label: this.label, groupId: '' }; }
  }
  class InputDeviceInfo extends MediaDeviceInfo { getCapabilities() { return {}; } }
  class OverconstrainedError extends DOMException {
    constructor(constraint, message) { if (arguments.length === 0) throw new TypeError('the name of a constraint is needed'); super(message === undefined ? '' : text(message), 'OverconstrainedError'); def(this, '_constraint', text(constraint)); }
    get constraint() { return this._constraint; }
  }
  const devices = () => {
    const [ins, outs] = JSON.parse(N.audio('devices'));
    return [...ins.map(([id, label]) => make(InputDeviceInfo, { id, label, kind: 'audioinput' })), ...outs.map(([id, label]) => make(MediaDeviceInfo, { id, label, kind: 'audiooutput' }))];
  };
  // The device that constraints ask for, and whether no other will do.
  const wished = (c) => {
    const v = c && typeof c === 'object' ? c.deviceId : undefined;
    if (v === undefined || v === null) return [[], false];
    const strict = typeof v === 'object' && !Array.isArray(v) && v.exact !== undefined, list = typeof v === 'object' && !Array.isArray(v) ? (strict ? v.exact : v.ideal) : v;
    return [list === undefined ? [] : [].concat(list).map(text), strict];
  };
  // There is no camera or screen to be had: asking says so, and nothing is made up.
  class MediaDevices extends EventTarget {
    constructor() { if (!making) illegal(); super(); }
    enumerateDevices() { return Promise.resolve().then(devices); }
    getSupportedConstraints() { return { deviceId: true, groupId: true, channelCount: true, sampleRate: true, sampleSize: true, latency: true, echoCancellation: true, noiseSuppression: true, autoGainControl: true }; }
    getUserMedia(constraints) {
      return rejected(() => {
        const c = dict(constraints, 'constraints');
        const wants = (v) => v !== undefined && v !== false && v !== null;
        if (!wants(c.audio) && !wants(c.video)) throw new TypeError('at least one of audio and video must be asked for');
        if (wants(c.video) || !JSON.parse(N.audio('devices'))[0].length) return Promise.reject(new DOMException('there is no device to capture from', 'NotFoundError'));
        const [ids, strict] = wished(c.audio), known = devices().filter((d) => d.kind === 'audioinput' && d.deviceId).map((d) => d.deviceId);
        const device = ids.find((d) => known.includes(d)) || '';
        // (Without leave it is not told that there is no such device.)
        if (strict && !device && !ids.includes('default') && known.length) return Promise.reject(new OverconstrainedError('deviceId', 'there is no such device'));
        return new Promise((yes, no) => {
          const n = ++asked;
          waiting.set(n, ([, id, name, why]) => {
            if (!id) { no(new DOMException(why, name)); return; }
            const all = devices().filter((d) => d.kind === 'audioinput'), it = all.find((d) => d.deviceId === device) || all[0];
            yes(new MediaStream([inner.trackOf('audio', id, { label: it ? it.label : '', device: it ? it.deviceId : '', asked: typeof c.audio === 'object' ? c.audio : {} })]));
          });
          N.audio('listen', n, device);
        });
      })();
    }
    getDisplayMedia() { return Promise.reject(new DOMException('the screen cannot be captured', 'NotAllowedError')); }
  }
  handlerProp(MediaDevices, ['devicechange']);
  // ---------------------------------------------------------------- senders, receivers, transceivers
  const DIRECTIONS = ['sendrecv', 'sendonly', 'recvonly', 'inactive'];
  // No codec is spoken here, and getCapabilities says so.
  class RTCRtpSender {
    constructor(pc, track, kind) { if (!making) illegal(); def(this, '_pc', pc); def(this, '_track', track); def(this, '_kind', kind); def(this, '_streams', []); }
    get track() { return this._track; }
    get transport() { return null; }
    get dtmf() { return null; }
    static getCapabilities(kind) { if (arguments.length === 0) throw new TypeError('a kind is needed'); kind = text(kind); return kind === 'audio' || kind === 'video' ? { codecs: [], headerExtensions: [] } : null; }
    getParameters() { return { transactionId: '', encodings: [], headerExtensions: [], rtcp: {}, codecs: [] }; }
    setParameters() { return Promise.reject(new DOMException('nothing is sent, so there is nothing to change', 'InvalidStateError')); }
    replaceTrack(track) {
      return rejected(() => {
        if (track !== null && !(track instanceof MediaStreamTrack)) throw new TypeError('not a track');
        if (track !== null && track._kind !== this._kind) throw new TypeError('a track of the other kind');
        if (this._tr && this._tr._stopped) fail('InvalidStateError', 'the transceiver is stopped');
        this._track = track;
        return Promise.resolve();
      })();
    }
    setStreams(...streams) { if (this._pc._closed) fail('InvalidStateError', 'the connection is closed'); for (const s of streams) if (!(s instanceof MediaStream)) throw new TypeError('not a stream'); this._streams = streams; }
    getStats() { return Promise.resolve(make(RTCStatsReport, [])); }
  }
  class RTCRtpReceiver {
    constructor(pc, kind) { if (!making) illegal(); def(this, '_pc', pc); def(this, '_track', make(MediaStreamTrack, kind)); }
    get track() { return this._track; }
    get transport() { return null; }
    static getCapabilities(kind) { if (arguments.length === 0) throw new TypeError('a kind is needed'); kind = text(kind); return kind === 'audio' || kind === 'video' ? { codecs: [], headerExtensions: [] } : null; }
    getParameters() { return { headerExtensions: [], rtcp: {}, codecs: [] }; }
    getContributingSources() { return []; }
    getSynchronizationSources() { return []; }
    getStats() { return Promise.resolve(make(RTCStatsReport, [])); }
  }
  class RTCRtpTransceiver {
    constructor(pc, kind, direction, track) {
      if (!making) illegal();
      def(this, '_pc', pc); def(this, '_kind', kind); def(this, '_direction', direction); def(this, '_current', null); def(this, '_mid', null); def(this, '_offered', null); def(this, '_stopped', false);
      def(this, '_sender', make(RTCRtpSender, pc, track, kind)); def(this, '_receiver', make(RTCRtpReceiver, pc, kind));
      def(this._sender, '_tr', this);
    }
    get mid() { return this._mid; }
    get sender() { return this._sender; }
    get receiver() { return this._receiver; }
    get stopped() { return this._stopped; }
    get direction() { return this._stopped ? 'stopped' : this._direction; }
    set direction(v) {
      v = text(v);
      if (!DIRECTIONS.includes(v)) return;
      if (this._pc._closed) fail('InvalidStateError', 'the connection is closed');
      if (this._stopped) fail('InvalidStateError', 'the transceiver is stopped');
      if (v !== this._direction) { this._direction = v; this._pc._wonder(); }
    }
    get currentDirection() { return this._stopped ? 'stopped' : this._current; }
    stop() {
      if (this._pc._closed) fail('InvalidStateError', 'the connection is closed');
      if (this._stopped) return;
      this._end();
      this._pc._wonder();
    }
    _end() { this._stopped = true; this._receiver._track._state = 'ended'; const i = this._pc._transceivers.indexOf(this); if (i >= 0) this._pc._transceivers.splice(i, 1); }
    setCodecPreferences(codecs) { if (seq(codecs, 'codecs').length) fail('InvalidModificationError', 'no codec is spoken here'); }
  }
  // ---------------------------------------------------------------- statistics
  class RTCStatsReport {
    constructor(list) { if (!making) illegal(); def(this, '_m', new Map(list.map((s) => [s.id, s]))); }
    get size() { return this._m.size; }
    get(k) { return this._m.get(k); }
    has(k) { return this._m.has(k); }
    forEach(f, self) { this._m.forEach((v, k) => f.call(self, v, k, this)); }
    entries() { return this._m.entries(); }
    keys() { return this._m.keys(); }
    values() { return this._m.values(); }
    [Symbol.iterator]() { return this._m.entries(); }
  }
  // ---------------------------------------------------------------- certificates
  class RTCCertificate {
    constructor(c) { if (!making) illegal(); def(this, '_c', c); }
    get expires() { return this._c.expires; }
    getFingerprints() { return [{ algorithm: 'sha-256', value: this._c.fingerprint.toLowerCase() }]; }
  }
  const certificate = () => {
    const c = ask('certificate');
    if (!c) fail('OperationError', 'no certificate could be made');
    return make(RTCCertificate, c);
  };
  // ---------------------------------------------------------------- transports
  class RTCIceTransport extends EventTarget {
    constructor(pc) { if (!making) illegal(); super(); def(this, '_pc', pc); def(this, '_state', 'new'); def(this, '_gathering', 'new'); def(this, '_pair', null); def(this, '_remote', null); }
    get role() { return this._pc._controlling === null ? 'unknown' : this._pc._controlling ? 'controlling' : 'controlled'; }
    get component() { return 'rtp'; }
    get state() { return this._state; }
    get gatheringState() { return this._gathering; }
    getLocalCandidates() { return this._pc._found.map((c) => this._pc._candidate(c)); }
    getRemoteCandidates() { return this._pc._heardOf.map((c) => new RTCIceCandidate({ candidate: c, sdpMid: this._pc._dataMid })); }
    getSelectedCandidatePair() { return this._state === 'closed' ? null : this._pair; }
    getLocalParameters() { return { usernameFragment: this._pc._ufrag, password: this._pc._pwd }; }
    getRemoteParameters() { return this._remote; }
  }
  handlerProp(RTCIceTransport, ['statechange', 'gatheringstatechange', 'selectedcandidatepairchange']);
  class RTCIceCandidatePair {
    constructor(local, remote) { if (!making) illegal(); def(this, '_local', local); def(this, '_remote', remote); }
  }
  slots(RTCIceCandidatePair, ['local', 'remote']);
  class RTCDtlsTransport extends EventTarget {
    constructor(ice) { if (!making) illegal(); super(); def(this, '_ice', ice); def(this, '_state', 'new'); }
    get iceTransport() { return this._ice; }
    get state() { return this._state; }
    getRemoteCertificates() { return this._cert && this._state !== 'closed' ? [N.unbase64(this._cert)] : []; }
  }
  handlerProp(RTCDtlsTransport, ['statechange', 'error']);
  class RTCSctpTransport extends EventTarget {
    constructor(dtls, most) { if (!making) illegal(); super(); def(this, '_dtls', dtls); def(this, '_state', 'connecting'); def(this, '_most', most); }
    get transport() { return this._dtls; }
    get state() { return this._state; }
    get maxMessageSize() { return this._most; }
    get maxChannels() { return this._state === 'connected' ? MOST_CHANNELS : null; }
  }
  handlerProp(RTCSctpTransport, ['statechange']);
  // ---------------------------------------------------------------- data channels
  const MOST_CHANNELS = 65535, OUR_LARGEST = 262144, MOST_QUEUED = 16 * 1024 * 1024;
  class RTCDataChannel extends EventTarget {
    constructor(pc, o) {
      if (!making) illegal();
      super();
      def(this, '_pc', pc); def(this, '_o', o); def(this, '_state', o.state || 'connecting'); def(this, '_queued', 0); def(this, '_low', 0); def(this, '_binary', 'arraybuffer'); def(this, '_told', false);
      def(this, '_count', { sent: 0, sentBytes: 0, got: 0, gotBytes: 0 });
    }
    get label() { return this._o.label; }
    get ordered() { return this._o.ordered; }
    get maxPacketLifeTime() { return this._o.maxPacketLifeTime; }
    get maxRetransmits() { return this._o.maxRetransmits; }
    get protocol() { return this._o.protocol; }
    get negotiated() { return this._o.negotiated; }
    get id() { return this._o.id; }
    get readyState() { return this._state; }
    get bufferedAmount() { return this._queued; }
    get bufferedAmountLowThreshold() { return this._low; }
    set bufferedAmountLowThreshold(v) { this._low = Number(v) >>> 0; }
    get binaryType() { return this._binary; }
    set binaryType(v) { v = text(v); if (v === 'blob' || v === 'arraybuffer') this._binary = v; }
    send(data) {
      if (arguments.length === 0) throw new TypeError('send needs something to send');
      if (this._state !== 'open') fail('InvalidStateError', 'the channel is not open');
      let kind = 1, bytes;
      if (data instanceof Blob) bytes = data._bytes;
      else if (data instanceof ArrayBuffer) bytes = new Uint8Array(data);
      else if (ArrayBuffer.isView(data)) bytes = new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
      else { kind = 0; bytes = utf8(usv(data)); }
      const sctp = this._pc._sctp;
      if (bytes.length > (sctp ? sctp._most : OUR_LARGEST)) throw new TypeError('the message is larger than the other side takes');
      let all = bytes.length;
      for (const c of this._pc._channels) all += c._queued;
      if (all > MOST_QUEUED) fail('OperationError', 'too much is waiting to be sent');
      const m = new Uint8Array(3 + bytes.length);
      m[0] = this._o.id >> 8; m[1] = this._o.id & 255; m[2] = kind; m.set(bytes, 3);
      this._queued += bytes.length; this._count.sent++; this._count.sentBytes += bytes.length;
      N.say(this._pc._n, 'bytes', N.byteString(m.buffer, 0, m.length));
    }
    close() {
      if (this._state === 'closing' || this._state === 'closed') return;
      this._state = 'closing';
      if (this._told) this._pc._tell({ op: 'close', sid: this._o.id });
      else later(() => this._ended());
    }
    _ended(error) {
      if (this._state === 'closed') return;
      this._state = 'closed';
      const pc = this._pc;
      pc._channels.delete(this);
      if (this._o.id !== null && pc._ids.get(this._o.id) === this) pc._ids.delete(this._o.id);
      pc._closedCount++;
      if (error) dispatch(this, new RTCErrorEvent('error', { error }));
      fire(this, 'close');
    }
    _sent(n) {
      const before = this._queued;
      this._queued = Math.max(0, before - n);
      if (before > this._low && this._queued <= this._low) fire(this, 'bufferedamountlow');
    }
    _message(kind, bytes) {
      if (this._state !== 'open') return;
      this._count.got++; this._count.gotBytes += bytes.length;
      const data = kind === 0 ? new TextDecoder().decode(bytes) : this._binary === 'blob' ? new Blob([bytes]) : bytes.slice().buffer;
      dispatch(this, new MessageEvent('message', { data }));
    }
  }
  handlerProp(RTCDataChannel, ['open', 'bufferedamountlow', 'error', 'closing', 'close', 'message']);
  // ---------------------------------------------------------------- what a connection is set up with
  function server(s) {
    s = dict(s, 'a server');
    const out = {};
    if (s.credential !== undefined) out.credential = text(s.credential);
    if (s.urls === undefined) throw new TypeError('urls is required');
    out.urls = typeof s.urls === 'object' && s.urls !== null ? seq(s.urls, 'urls').map(text) : [text(s.urls)];
    if (s.username !== undefined) out.username = text(s.username);
    return out;
  }
  function configuration(c) {
    c = dict(c, 'the configuration');
    const out = { bundlePolicy: 'balanced', certificates: undefined, iceCandidatePoolSize: 0, iceServers: [], iceTransportPolicy: 'all', rtcpMuxPolicy: 'require' };
    if (c.bundlePolicy !== undefined) out.bundlePolicy = oneOf(c.bundlePolicy, ['balanced', 'max-compat', 'max-bundle'], 'bundle policy');
    if (c.certificates !== undefined) out.certificates = seq(c.certificates, 'certificates').map((x) => { if (!(x instanceof RTCCertificate)) throw new TypeError('not a certificate'); return x; });
    if (c.iceCandidatePoolSize !== undefined) out.iceCandidatePoolSize = whole(c.iceCandidatePoolSize, 0, 255, 'iceCandidatePoolSize');
    if (c.iceServers !== undefined) out.iceServers = seq(c.iceServers, 'iceServers').map(server);
    if (c.iceTransportPolicy !== undefined) out.iceTransportPolicy = oneOf(c.iceTransportPolicy, ['relay', 'all'], 'transport policy');
    if (c.rtcpMuxPolicy !== undefined) out.rtcpMuxPolicy = oneOf(c.rtcpMuxPolicy, ['require'], 'policy');
    // Understood as Web IDL has it; now is it something to go by?
    for (const x of out.certificates || []) if (x._c.expires <= Date.now()) fail('InvalidAccessError', 'a certificate has expired');
    for (const s of out.iceServers) {
      if (s.urls.length === 0) fail('SyntaxError', 'a server needs an address');
      for (const u of s.urls) {
        const at = ask('server', u);
        if (!at) fail('SyntaxError', `'${u}' is not the address of a STUN or TURN server`);
        if (at.turn) {
          if (s.username === undefined || s.credential === undefined) fail('InvalidAccessError', 'a TURN server needs a name and a password');
          if (utf8(s.username).length > 509 || s.credential === '') fail('InvalidAccessError', 'not a name and a password for a TURN server');
        }
      }
    }
    return out;
  }
  // ---------------------------------------------------------------- the connection
  const hear = (pc, type, ev) => dispatch(pc, ev || new Event(type));
  class RTCPeerConnection extends EventTarget {
    constructor() {
      super();
      const c = configuration(arguments[0]);
      const own = (k, v) => def(this, '_' + k, v);
      own('config', c); own('closed', false); own('signaling', 'stable'); own('gathering', 'new'); own('iceState', 'new'); own('state', 'new');
      own('local', { pending: null, current: null }); own('remote', { pending: null, current: null }); own('lastOffer', null); own('lastAnswer', null);
      own('ops', []); own('channels', new Set()); own('ids', new Map()); own('transceivers', []); own('wanted', []); own('sections', []);
      own('sctp', null); own('dtls', null); own('ice', null); own('trickle', null); own('n', 0); own('waiting', []); own('opened', false);
      own('ufrag', letters(4)); own('pwd', letters(24)); own('session', String(1 + Math.floor(Math.random() * 9007199254740990))); own('version', 1); own('mids', 0); own('dataMid', null);
      own('client', null); own('controlling', null); own('found', []); own('done', false); own('heardOf', []); own('toldRemote', false);
      own('needed', false); own('wondering', false); own('openedCount', 0); own('closedCount', 0); own('dtlsState', 'new'); own('pair', null); own('readSome', 0); own('asking', []); own('own', null); own('restart', null);
      own('idpLoginUrl', null);
    }
    // -------- what it was told
    getConfiguration() {
      const c = this._config;
      const out = { bundlePolicy: c.bundlePolicy, certificates: (c.certificates || []).slice(), iceCandidatePoolSize: c.iceCandidatePoolSize, iceServers: c.iceServers.map((s) => Object.assign({}, s, { urls: s.urls.slice() })), iceTransportPolicy: c.iceTransportPolicy, rtcpMuxPolicy: c.rtcpMuxPolicy };
      return out;
    }
    setConfiguration() {
      const c = configuration(arguments[0]), was = this._config;
      if (this._closed) fail('InvalidStateError', 'the connection is closed');
      if (c.certificates !== undefined && (!was.certificates || c.certificates.length !== was.certificates.length || c.certificates.some((x, i) => x !== was.certificates[i]))) fail('InvalidModificationError', 'the certificates cannot be changed');
      if (c.bundlePolicy !== was.bundlePolicy) fail('InvalidModificationError', 'bundlePolicy cannot be changed');
      if (c.rtcpMuxPolicy !== was.rtcpMuxPolicy) fail('InvalidModificationError', 'rtcpMuxPolicy cannot be changed');
      if (c.iceCandidatePoolSize !== was.iceCandidatePoolSize && (this._local.pending || this._local.current)) fail('InvalidModificationError', 'iceCandidatePoolSize cannot be changed now');
      c.certificates = was.certificates;
      this._config = c;
    }
    static generateCertificate(how) {
      return rejected(() => {
        if (arguments.length === 0) throw new TypeError('generateCertificate needs to be told what kind of key');
        const name = (typeof how === 'object' && how !== null ? text(how.name) : text(how)).toUpperCase();
        if (typeof how === 'object' && how !== null && how.name === undefined) throw new TypeError('the algorithm needs a name');
        // Keys on the curve P-256 are what is made here.
        if (name !== 'ECDSA' || typeof how !== 'object' || text(how.namedCurve) !== 'P-256') fail('NotSupportedError', 'only ECDSA keys on P-256 are made');
        const c = certificate();
        if (how.expires !== undefined) { const ms = Number(how.expires); if (!(ms >= 0)) throw new TypeError('expires is not a time'); c._c.expires = Math.min(c._c.expires, Date.now() + ms); }
        return Promise.resolve(c);
      })();
    }
    // -------- how it stands
    get localDescription() { return shown(this._local.pending || this._local.current); }
    get currentLocalDescription() { return shown(this._local.current); }
    get pendingLocalDescription() { return shown(this._local.pending); }
    get remoteDescription() { return shown(this._remote.pending || this._remote.current); }
    get currentRemoteDescription() { return shown(this._remote.current); }
    get pendingRemoteDescription() { return shown(this._remote.pending); }
    get signalingState() { return this._signaling; }
    get iceGatheringState() { return this._gathering; }
    get iceConnectionState() { return this._iceState; }
    get connectionState() { return this._state; }
    get canTrickleIceCandidates() { return this._trickle; }
    get sctp() { return this._sctp; }
    get idpLoginUrl() { return this._idpLoginUrl; }
    get peerIdentity() { return new Promise(() => {}); }
    // -------- one thing after another (the operations chain)
    _chain(op) {
      if (this._closed) return Promise.reject(new DOMException('the connection is closed', 'InvalidStateError'));
      return new Promise((resolve, reject) => {
        const run = () => {
          let p;
          try { p = Promise.resolve(op()); } catch (e) { p = Promise.reject(e); }
          const next = (settle) => (v) => {
            if (this._closed) return;
            settle(v);
            this._ops.shift();
            if (this._ops.length) this._ops[0]();
            else if (this._wondering) { this._wondering = false; this._wonder(); }
          };
          p.then(next(resolve), next(reject));
        };
        this._ops.push(run);
        if (this._ops.length === 1) run();
      });
    }
    // -------- is there something new to agree on?
    _unsettled() {
      if (this._restart && this._signaling === 'stable') return true;
      if (this._wanted.includes('data') && !this._sections.some((s) => s.kind === 'application')) return true;
      return this._transceivers.some((t) => !t._stopped && t._mid === null);
    }
    _wonder() {
      if (this._ops.length) { this._wondering = true; return; }
      later(() => {
        if (this._closed) return;
        if (this._ops.length) { this._wondering = true; return; }
        if (this._signaling !== 'stable') return;
        if (!this._unsettled()) { this._needed = false; return; }
        if (this._needed) return;
        this._needed = true;
        hear(this, 'negotiationneeded');
      });
    }
    // -------- offers and answers
    createOffer(a, b, c) { return arguments.length >= 2 ? told(this._createOffer(c), a, b) : this._createOffer(a); }
    createAnswer(a, b) { return arguments.length >= 2 ? told(this._createAnswer(), a, b) : this._createAnswer(); }
    _createOffer(options) {
      let o;
      try { o = dict(options, 'options'); } catch (e) { return Promise.reject(e); }
      if (this._closed) return Promise.reject(new DOMException('the connection is closed', 'InvalidStateError'));
      for (const [k, kind] of [['offerToReceiveAudio', 'audio'], ['offerToReceiveVideo', 'video']]) {
        if (o[k] && !this._transceivers.some((t) => t._kind === kind && !t._stopped)) this.addTransceiver(kind, { direction: 'recvonly' });
      }
      return this._chain(() => { if (o.iceRestart) this._startOver(); return this._offerNow(); });
    }
    _offerNow() {
        if (this._signaling !== 'stable' && this._signaling !== 'have-local-offer') fail('InvalidStateError', 'an offer cannot be made now');
        return Promise.resolve().then(() => {
          // What there was before, and then what was asked for since, in the order of asking.
          const plan = this._sections.map((s) => Object.assign({}, s, s.accepted ? { setup: 'actpass' } : {}));
          for (const w of this._wanted) {
            if (w === 'data') {
              if (!plan.some((s) => s.kind === 'application' && s.accepted)) plan.push({ kind: 'application', mid: this._dataMid === null ? (this._dataMid = String(this._mids++)) : this._dataMid, accepted: true, proto: 'UDP/DTLS/SCTP', fmts: ['webrtc-datachannel'], setup: 'actpass' });
            } else if (!w._stopped && w._mid === null) {
              if (w._offered === null) w._offered = String(this._mids++);
              plan.push({ kind: w._kind, mid: w._offered, accepted: false, proto: 'UDP/TLS/RTP/SAVPF', fmts: ['0'] });
            }
          }
          this._lastOffer = { sdp: this._write(plan), plan, fresh: this._restart, asked: this._wanted.length };
          return { type: 'offer', sdp: this._lastOffer.sdp };
        });
    }
    _createAnswer() {
      if (this._closed) return Promise.reject(new DOMException('the connection is closed', 'InvalidStateError'));
      return this._chain(() => this._answerNow());
    }
    _answerNow() {
        if (this._signaling !== 'have-remote-offer' && this._signaling !== 'have-local-pranswer') fail('InvalidStateError', 'there is no offer to answer');
        return Promise.resolve().then(() => {
          let data = false;
          const media = this._remote.pending.media, ready = (m) => m && m.port !== 0 && m.ufrag && m.pwd && m.fingerprints.length;
          // Data that shares its way with media before it: the first of the bundle holds the way
          // (RFC 9143), and turning it down would take the data with it. It is taken up with nothing
          // sent in it.
          const channel = media.find((m) => m.kind === 'application' && m.port !== 0), bundle = channel && this._remote.pending.bundles.find((b) => b.includes(channel.mid));
          const lead = bundle ? media.find((m) => m.mid === bundle[0]) : null;
          const setupFor = (m) => (this._client !== null ? (this._client ? 'active' : 'passive') : m.setup === 'active' ? 'passive' : 'active');
          const plan = media.map((m, i) => {
            const mid = m.mid === null ? String(i) : m.mid;
            // The one thing taken up: data channels, as they are spoken of now.
            if (m.kind === 'application' && m.proto === 'UDP/DTLS/SCTP' && !data && ready(m)) {
              data = true;
              return { kind: m.kind, mid, accepted: true, proto: m.proto, fmts: ['webrtc-datachannel'], setup: setupFor(ready(lead) ? lead : m) };
            }
            if (m === lead && (m.kind === 'audio' || m.kind === 'video') && ready(m)) return { kind: m.kind, mid, accepted: true, proto: m.proto, fmts: m.fmts.slice(0, 1), map: m.map, setup: setupFor(m) };
            return { kind: m.kind, mid, accepted: false, proto: m.proto, fmts: m.fmts.slice(0, 1) };
          });
          // The other side starts over: so does this one (RFC 9429, 5.3.1).
          const taken = plan.findIndex((s) => s.accepted);
          if (taken >= 0 && this._ice && this._ice._remote && media[taken].ufrag !== this._ice._remote.usernameFragment) this._startOver();
          this._lastAnswer = { sdp: this._write(plan), plan, fresh: this._restart };
          return { type: 'answer', sdp: this._lastAnswer.sdp };
        });
    }
    _write(plan) {
      this._certificate();
      const fresh = this._restart, media = plan.map((s) => (s.accepted ? Object.assign(fresh ? {} : { candidates: this._found, ended: this._done }, s) : s));
      return ask('write', JSON.stringify({ id: this._session, version: this._version++, ufrag: fresh ? fresh.ufrag : this._ufrag, pwd: fresh ? fresh.pwd : this._pwd, fingerprint: this._certificate().fingerprint, media }));
    }
    // The certificate it shows: the first it was given, or one made when it is first needed.
    _certificate() { return this._own || (this._own = (this._config.certificates && this._config.certificates[0] || certificate())._c); }
    setLocalDescription(d, ok, bad) { return arguments.length >= 2 ? told(this._setLocal(d), ok, bad) : this._setLocal(d); }
    setRemoteDescription(d, ok, bad) { return arguments.length >= 2 ? told(this._setRemote(d, arguments.length), ok, bad) : this._setRemote(d, arguments.length); }
    _setLocal(d) {
      let type, sdp;
      try { d = dict(d, 'the description'); sdp = d.sdp === undefined ? '' : text(d.sdp); type = d.type === undefined ? undefined : oneOf(d.type, TYPES, 'type of description'); } catch (e) { return Promise.reject(e); }
      return this._chain(() => {
        if (type !== undefined) this._fits(true, type);
        if (type === undefined) type = ['stable', 'have-local-offer', 'have-remote-pranswer'].includes(this._signaling) ? 'offer' : 'answer';
        const last = type === 'offer' ? this._lastOffer : type === 'rollback' ? null : this._lastAnswer;
        if (type !== 'rollback' && sdp !== '' && (!last || sdp !== last.sdp)) fail('InvalidModificationError', 'the description is not the one that was made here');
        // What was made before is set if it still says how things are.
        if (type === 'rollback' || sdp !== '' || (last && !last.old && last.fresh === this._restart && (type !== 'offer' || last.asked === this._wanted.length))) return this._apply(true, type, last);
        const made = type === 'offer' ? this._offerNow() : this._answerNow();
        return made.then(() => this._apply(true, type, type === 'offer' ? this._lastOffer : this._lastAnswer));
      });
    }
    _setRemote(d, n) {
      let type, sdp;
      try {
        if (n === 0) throw new TypeError('setRemoteDescription needs a description');
        d = dict(d, 'the description');
        if (d.type === undefined) throw new TypeError('type is required');
        sdp = d.sdp === undefined ? '' : text(d.sdp); type = oneOf(d.type, TYPES, 'type of description');
      } catch (e) { return Promise.reject(e); }
      return this._chain(() => {
        if (type === 'rollback') return this._apply(false, type, null);
        // An offer while one of ours is out: ours is taken back first.
        const back = type === 'offer' && this._signaling === 'have-local-offer';
        if (!back) this._fits(false, type);
        const read = ask('read', sdp);
        if (read.error) throw new RTCError({ errorDetail: 'sdp-syntax-error', sdpLineNumber: read.line === null ? undefined : read.line }, read.error);
        if (read.media.some((m) => m.port !== 0 && !m.mux && m.kind !== 'application')) fail('InvalidAccessError', 'media without rtcp-mux cannot be taken');
        return (back ? this._apply(true, 'rollback', null) : Promise.resolve()).then(() => this._apply(false, type, read));
      });
    }
    // May a description of this type be set now?
    _fits(local, type) {
      const s = this._signaling;
      const ok = type === 'rollback' ? s === (local ? 'have-local-offer' : 'have-remote-offer')
        : type === 'offer' ? s === 'stable' || s === (local ? 'have-local-offer' : 'have-remote-offer')
        : local ? s === 'have-remote-offer' || s === 'have-local-pranswer' : s === 'have-local-offer' || s === 'have-remote-pranswer';
      if (!ok) fail('InvalidStateError', `a description of type ${type} cannot be set when the state is ${s}`);
    }
    // Set a description: `what` is what was made here (local) or what was read (remote).
    _apply(local, type, what) {
      return Promise.resolve().then(() => {
        this._fits(local, type);
        const mine = this._local, theirs = this._remote, was = this._signaling;
        if (type === 'rollback') {
          mine.pending = theirs.pending = null;
          this._signaling = 'stable';
          // What was only offered is gone with the offer.
          if (!this._sections.some((s) => s.accepted) && this._sctp) this._sctp = null;
        } else if (local) {
          mine.pending = { type, sdp: what.sdp, plan: what.plan };
        } else {
          const offer = mine.pending;
          if (type !== 'offer') {
            if (what.media.length !== offer.plan.length || what.media.some((m, i) => m.kind !== offer.plan[i].kind)) fail('InvalidAccessError', 'the answer does not match the offer');
            const i = offer.plan.findIndex((s) => s.kind === 'application' && s.accepted);
            if (i >= 0 && what.media[i].port !== 0 && (!what.media[i].ufrag || !what.media[i].pwd || !what.media[i].fingerprints.length)) fail('InvalidAccessError', 'the answer lacks what a transport needs');
          }
          theirs.pending = { type, sdp: what.sdp, media: what.media, bundles: what.bundles };
          const all = what.media.filter((m) => m.port !== 0);
          this._trickle = all.length === 0 || all.some((m) => m.trickle);
          if (type === 'offer' && !this._sctp && all.some((m) => m.kind === 'application')) { this._transports(); this._sctp = make(RTCSctpTransport, this._dtls, 65536); }
        }
        if (type === 'offer') this._signaling = local ? 'have-local-offer' : 'have-remote-offer';
        else if (type === 'pranswer') this._signaling = local ? 'have-local-pranswer' : 'have-remote-pranswer';
        else if (type === 'answer') {
          const [offer, answer] = local ? [theirs.pending, mine.pending] : [mine.pending, theirs.pending];
          this._agreed(local, offer, answer);
          mine.current = mine.pending; theirs.current = theirs.pending; mine.pending = theirs.pending = null;
          this._signaling = 'stable';
        }
        if (local && type !== 'rollback' && what.plan.some((s) => s.accepted)) {
          this._open(type === 'offer');
          if (type === 'offer' && !this._sctp) this._sctp = make(RTCSctpTransport, this._dtls, 65536);
          if (what.fresh && what.fresh === this._restart) {
            // Starting over: the thread takes the new name, and tells again what can be reached.
            this._restart = null;
            this._ufrag = what.fresh.ufrag; this._pwd = what.fresh.pwd; this._found = []; this._done = false;
            if (this._gathering === 'complete') this._gathering = 'new';
            this._tell({ op: 'local', ufrag: this._ufrag, pwd: this._pwd });
          }
        }
        if (type === 'pranswer') this._meet(local, local ? theirs.pending : mine.pending, local ? mine.pending : theirs.pending);
        if (!local && type !== 'rollback') for (const m of what.media) { for (const c of m.candidates) this._their(c); if (m.ended && m.port !== 0) this._tell({ op: 'end' }); }
        if (this._signaling !== was) hear(this, 'signalingstatechange');
        if (this._signaling === 'stable') { for (const last of [this._lastOffer, this._lastAnswer]) if (last) last.old = true; this._needed = false; this._wonder(); }
      });
    }
    // An answer is set: what was agreed is what there is from now on.
    _agreed(local, offer, answer) {
      const plan = local ? answer.plan : offer.plan, far = local ? offer.media : answer.media;
      this._sections = plan.map((s, i) => Object.assign({}, s, { accepted: s.accepted && far[i].port !== 0 }));
      this._sections.forEach((s, i) => {
        if (s.kind === 'application') { if (this._dataMid === null) this._dataMid = s.mid; return; }
        // Media: taken up by neither side here, so its transceiver has nothing more to do.
        let t = this._wanted.find((w) => w !== 'data' && (w._mid === s.mid || w._offered === s.mid));
        if (t) { t._mid = s.mid; t._current = 'inactive'; if (!t._stopped) t._end(); }
      });
      this._meet(local, offer, answer);
      const data = this._sections.find((s) => s.kind === 'application');
      if (!data || !data.accepted) this._sctp = null;
      if (data && !data.accepted) for (const ch of Array.from(this._channels)) ch._ended(new RTCError({ errorDetail: 'data-channel-failure' }, 'the other side takes no data channels'));
    }
    // Both sides' transports are known: who starts the handshake, and so who numbers channels how.
    _meet(local, offer, answer) {
      const plan = local ? answer.plan : offer.plan, far = local ? offer.media : answer.media;
      const i = plan.findIndex((s, j) => s.kind === 'application' && s.accepted && far[j].port !== 0);
      if (i < 0) return;
      // The way is that of the first medium taken up; the rest is about the channels.
      const m = far[i], j = plan.findIndex((s, k) => s.accepted && far[k].port !== 0), way = far[j];
      if (this._client === null) this._client = local ? plan[j].setup === 'active' : way.setup === 'passive';
      this._transports();
      const theirs = m.maxMessageSize === null ? 65536 : m.maxMessageSize === 0 ? Infinity : m.maxMessageSize;
      if (!this._sctp) this._sctp = make(RTCSctpTransport, this._dtls, 0);
      this._sctp._most = Math.min(theirs, OUR_LARGEST);
      if ((!this._toldRemote || way.ufrag !== this._ice._remote.usernameFragment) && way.ufrag && way.pwd) {
        this._toldRemote = true;
        this._ice._remote = { usernameFragment: way.ufrag, password: way.pwd };
        this._tell({ op: 'remote', ufrag: way.ufrag, pwd: way.pwd, fingerprints: way.fingerprints, client: this._client, port: m.sctpPort === null ? 5000 : m.sctpPort });
      }
      for (const ch of this._channels) this._number(ch);
    }
    _transports() { if (!this._ice) { this._ice = make(RTCIceTransport, this); this._dtls = make(RTCDtlsTransport, this._ice); } }
    // Give a channel its number, if it has none and it is known which numbers are ours, and tell the thread of it.
    _number(ch) {
      const o = ch._o;
      if (o.id === null) {
        if (this._client === null) return;
        let id = this._client ? 0 : 1;
        while (this._ids.has(id)) id += 2;
        if (id >= MOST_CHANNELS) { later(() => ch._ended(new RTCError({ errorDetail: 'data-channel-failure' }, 'there are no more channels to be had'))); return; }
        o.id = id; this._ids.set(id, ch);
      }
      if (ch._told || this._client === null || ch._state === 'closed') return;
      ch._told = true;
      if (!o.remote) this._tell({ op: 'channel', sid: o.id, label: o.label, protocol: o.protocol, negotiated: o.negotiated, unordered: !o.ordered, retransmits: o.maxRetransmits === null ? undefined : o.maxRetransmits, lifetime: o.maxPacketLifeTime === null ? undefined : o.maxPacketLifeTime });
      if (ch._state === 'closing') this._tell({ op: 'close', sid: o.id });
    }
    // -------- the network side
    _tell(order) { if (this._n) N.say(this._n, 'text', JSON.stringify(order)); else if (!this._closed && this._waiting.length < 4096) this._waiting.push(order); }
    _open(offering) {
      if (this._opened) return;
      this._opened = true;
      this._controlling = offering;
      this._transports();
      const servers = [];
      for (const s of this._config.iceServers) for (const u of s.urls) { const at = ask('server', u); if (at && !at.turn && !at.secure) servers.push([at.host, at.port]); }
      this._n = N.rtc('open', JSON.stringify({ ufrag: this._ufrag, pwd: this._pwd, cert: this._certificate().id, controlling: offering, relay: this._config.iceTransportPolicy === 'relay', servers }));
      if (!this._n) {
        // There is to be no network side: nothing is found, and nothing will connect.
        later(() => { if (!this._closed) { this._gather('gathering'); this._heard([0, 'text', '{"e":"gathered"}']); } });
        return;
      }
      sockets.set(this._n, this);
      for (const o of this._waiting.splice(0)) N.say(this._n, 'text', JSON.stringify(o));
      later(() => { if (!this._closed) this._gather('gathering'); });
    }
    _gather(state) {
      if (this._gathering === state || (state === 'gathering' && this._gathering === 'complete')) return;
      this._gathering = state; this._ice._gathering = state;
      fire(this._ice, 'gatheringstatechange');
      hear(this, 'icegatheringstatechange');
    }
    _candidate(line) { const d = this._local.pending || this._local.current, i = this._index(); return new RTCIceCandidate({ candidate: line, sdpMid: i < 0 ? this._dataMid : d.plan[i].mid, sdpMLineIndex: i < 0 ? 0 : i, usernameFragment: this._ufrag }); }
    // The other side's candidate that is in use. If the page was not told of it, neither is its address.
    _far(line) {
      if (line) return new RTCIceCandidate({ candidate: line, sdpMid: this._dataMid });
      const c = new RTCIceCandidate({ sdpMid: this._dataMid });
      Object.assign(c._c, { type: 'prflx', protocol: 'udp', component: 'rtp', port: this._pair.farPort });
      return c;
    }
    // Where the transport's medium is in the local description.
    _index() { const d = this._local.pending || this._local.current; return d ? d.plan.findIndex((s) => s.accepted) : -1; }
    // Add a line to the transport's medium in the descriptions of one side.
    _note(side, line, index) {
      for (const k of ['pending', 'current']) {
        const d = side[k];
        if (!d) continue;
        const i = index === undefined ? (d.plan ? d.plan.findIndex((s) => s.accepted) : -1) : index;
        const sdp = i < 0 ? null : ask('add', d.sdp, i, line);
        if (sdp) side[k] = Object.assign({}, d, { sdp });
      }
    }
    _their(line) {
      if (this._heardOf.length < 256) this._heardOf.push(line);
      this._tell({ op: 'candidate', c: line });
    }
    _heard(m) {
      if (m[1] === 'close') { sockets.delete(m[0]); return; }
      if (this._closed) return;
      if (m[1] === 'bytes') {
        const b = new Uint8Array(N.bytes(m[2])), ch = this._ids.get((b[0] << 8) | b[1]);
        // Say now and then how much has been read: the other side is held back until it is.
        this._readSome += b.length - 3;
        if (this._readSome >= 65536) { this._tell({ op: 'read', n: this._readSome }); this._readSome = 0; }
        if (ch) ch._message(b[2], b.subarray(3));
        return;
      }
      const e = JSON.parse(m[2]), ch = e.sid === undefined ? null : this._ids.get(e.sid);
      switch (e.e) {
        case 'candidate':
          this._gather('gathering');
          this._found.push(e.c);
          this._note(this._local, e.c);
          hear(this, 'icecandidate', new RTCPeerConnectionIceEvent('icecandidate', { candidate: this._candidate(e.c) }));
          break;
        case 'gathered':
          this._done = true;
          this._note(this._local, 'end-of-candidates');
          this._gather('complete');
          hear(this, 'icecandidate', new RTCPeerConnectionIceEvent('icecandidate', { candidate: null }));
          break;
        case 'ice': {
          // Having finished is having connected, for those who ask how the connection is.
          const state = e.state === 'completed' ? 'connected' : e.state;
          if (state === this._iceState) break;
          this._iceState = state; this._ice._state = state;
          fire(this._ice, 'statechange');
          hear(this, 'iceconnectionstatechange');
          this._settle();
          break;
        }
        case 'pair':
          this._pair = e;
          this._ice._pair = make(RTCIceCandidatePair, this._found.length ? this._candidate(this._found[0]) : null, this._far(e.far));
          fire(this._ice, 'selectedcandidatepairchange');
          break;
        case 'dtls':
          this._dtlsState = e.state; this._dtls._state = e.state; if (e.cert) def(this._dtls, '_cert', e.cert);
          fire(this._dtls, 'statechange');
          if (e.state === 'failed') {
            const error = new RTCError({ errorDetail: /fingerprint/.test(e.error) ? 'fingerprint-failure' : 'dtls-failure' }, e.error);
            dispatch(this._dtls, new RTCErrorEvent('error', { error }));
            for (const c of Array.from(this._channels)) c._ended(error);
          }
          this._settle();
          break;
        case 'sctp':
          if (this._sctp && this._sctp._state !== 'closed') { this._sctp._state = e.state; fire(this._sctp, 'statechange'); }
          if (e.state === 'closed') {
            // Broken off by the other side, as when it closes its connection, is an error to the channels.
            const why = e.error ? { errorDetail: 'sctp-failure', sctpCauseCode: e.cause === null ? undefined : e.cause } : null;
            for (const c of Array.from(this._channels)) if (c._told) c._ended(why && new RTCError(why, 'the other side ended the connection'));
          }
          break;
        case 'open':
          if (ch && ch._state === 'connecting') { ch._state = 'open'; this._openedCount++; fire(ch, 'open'); }
          break;
        case 'channel': {
          if (this._ids.has(e.sid)) break;
          const c = make(RTCDataChannel, this, { label: e.label, protocol: e.protocol, ordered: !e.unordered, maxRetransmits: e.retransmits === null ? null : e.retransmits, maxPacketLifeTime: e.lifetime === null ? null : e.lifetime, negotiated: false, id: e.sid, remote: true, state: 'open' });
          c._told = true;
          this._channels.add(c); this._ids.set(e.sid, c); this._openedCount++;
          hear(this, 'datachannel', new RTCDataChannelEvent('datachannel', { channel: c }));
          if (c._state === 'open') fire(c, 'open');
          break;
        }
        case 'stats': { const f = this._asking.shift(); if (f) f(e); break; }
        case 'sent': if (ch) ch._sent(e.bytes); break;
        case 'closing': if (ch && ch._state !== 'closing' && ch._state !== 'closed') { ch._state = 'closing'; fire(ch, 'closing'); } break;
        case 'closed': if (ch) ch._ended(); break;
      }
    }
    // How the connection as a whole is, from how its parts are.
    _settle() {
      const ice = this._iceState, dtls = this._dtlsState;
      const state = ice === 'failed' || dtls === 'failed' ? 'failed' : ice === 'disconnected' ? 'disconnected' : ice === 'new' && (dtls === 'new' || dtls === 'closed') ? 'new'
        : ice === 'connected' && (dtls === 'connected' || dtls === 'closed') ? 'connected' : 'connecting';
      if (state === this._state) return;
      this._state = state;
      hear(this, 'connectionstatechange');
    }
    addIceCandidate(c, ok, bad) { return arguments.length >= 2 ? told(this._addCandidate(c), ok, bad) : this._addCandidate(c); }
    _addCandidate(c) {
      let line, mid, index, ufrag;
      try {
        c = c instanceof RTCIceCandidate ? c._c : dict(c, 'the candidate');
        // Each is read once, in the order of their names.
        const once = (v, f) => (v === undefined || v === null ? null : f(v));
        line = c.candidate; line = line === undefined ? '' : bare(text(line)); index = once(c.sdpMLineIndex, short); mid = once(c.sdpMid, text); ufrag = once(c.usernameFragment, text);
        if (line !== '' && mid === null && index === null) throw new TypeError('a candidate needs sdpMid or sdpMLineIndex');
      } catch (e) { return Promise.reject(e); }
      return this._chain(() => {
        const d = this._remote.pending || this._remote.current;
        if (!d) fail('InvalidStateError', 'there is no remote description yet');
        let i = null;
        if (mid !== null) { i = d.media.findIndex((m) => m.mid === mid); if (i < 0) fail('OperationError', 'no medium is called ' + mid); }
        else if (index !== null) { i = index; if (i >= d.media.length) fail('OperationError', 'there is no medium ' + index); }
        if (ufrag !== null && !(i === null ? d.media : [d.media[i]]).some((m) => m.ufrag === ufrag)) fail('OperationError', 'the candidate is for another session');
        return Promise.resolve().then(() => {
          if (line !== '' && !ask('candidate', line)) fail('OperationError', 'the candidate cannot be read');
          const where = i === null ? d.media.map((m, j) => j) : [i];
          for (const j of where) this._note(this._remote, line === '' ? 'end-of-candidates' : line, j);
          if (line === '') this._tell({ op: 'end' });
          else this._their(line);
        });
      });
    }
    // Another name and password for the way between the two, once there is one to replace.
    _startOver() { if (this._opened && !this._restart) this._restart = { ufrag: letters(4), pwd: letters(24) }; }
    restartIce() { if (this._closed || !this._opened) return; this._startOver(); this._wonder(); }
    // -------- data channels
    createDataChannel(label) {
      if (arguments.length === 0) throw new TypeError('createDataChannel needs a label');
      label = usv(label);
      const init = dict(arguments[1], 'options');
      // As Web IDL reads the options: in the order of their names.
      const o = { label, id: null, maxPacketLifeTime: null, maxRetransmits: null, negotiated: false, ordered: true, protocol: '', remote: false };
      if (init.id !== undefined && init.id !== null) o.id = whole(init.id, 0, 65535, 'id');
      if (init.maxPacketLifeTime !== undefined && init.maxPacketLifeTime !== null) o.maxPacketLifeTime = whole(init.maxPacketLifeTime, 0, 65535, 'maxPacketLifeTime');
      if (init.maxRetransmits !== undefined && init.maxRetransmits !== null) o.maxRetransmits = whole(init.maxRetransmits, 0, 65535, 'maxRetransmits');
      if (init.negotiated !== undefined) o.negotiated = !!init.negotiated;
      if (init.ordered !== undefined) o.ordered = !!init.ordered;
      if (init.protocol !== undefined) o.protocol = usv(init.protocol);
      if (this._closed) fail('InvalidStateError', 'the connection is closed');
      if (utf8(o.label).length > 65535) throw new TypeError('the label is too long');
      if (utf8(o.protocol).length > 65535) throw new TypeError('the protocol is too long');
      if (!o.negotiated) o.id = null;
      else if (o.id === null) throw new TypeError('a channel agreed on beforehand needs an id');
      if (o.maxPacketLifeTime !== null && o.maxRetransmits !== null) throw new TypeError('maxPacketLifeTime and maxRetransmits cannot both be set');
      if (o.id === 65535) throw new TypeError('65535 is not an id');
      if (o.id !== null && this._ids.has(o.id)) fail('OperationError', 'the id is in use');
      if (o.id === null && this._client !== null) { let id = this._client ? 0 : 1; while (this._ids.has(id)) id += 2; if (id >= MOST_CHANNELS) fail('OperationError', 'there are no more channels to be had'); }
      const ch = make(RTCDataChannel, this, o);
      this._channels.add(ch);
      if (o.id !== null) this._ids.set(o.id, ch);
      this._number(ch);
      if (!this._wanted.includes('data')) { this._wanted.push('data'); this._wonder(); }
      return ch;
    }
    // -------- media
    addTransceiver(what) {
      if (arguments.length === 0) throw new TypeError('addTransceiver needs a track or a kind');
      const track = what instanceof MediaStreamTrack ? what : null, kind = track ? track._kind : text(what);
      const init = dict(arguments[1], 'options');
      const direction = init.direction === undefined ? 'sendrecv' : oneOf(init.direction, DIRECTIONS, 'direction');
      const encodings = init.sendEncodings === undefined ? [] : seq(init.sendEncodings, 'sendEncodings');
      const streams = init.streams === undefined ? [] : seq(init.streams, 'streams');
      if (!track && kind !== 'audio' && kind !== 'video') throw new TypeError(`'${kind}' is not a kind of media`);
      for (const s of streams) if (!(s instanceof MediaStream)) throw new TypeError('streams must be MediaStreams');
      for (const e of encodings) { dict(e, 'an encoding'); if (e.rid !== undefined && !/^[A-Za-z0-9]{1,255}$/.test(text(e.rid))) throw new TypeError('not a rid'); if (e.scaleResolutionDownBy !== undefined && !(Number(e.scaleResolutionDownBy) >= 1)) throw new RangeError('scaleResolutionDownBy must be at least 1'); if (e.maxFramerate !== undefined && !(Number(e.maxFramerate) >= 0)) throw new RangeError('maxFramerate cannot be negative'); }
      if (this._closed) fail('InvalidStateError', 'the connection is closed');
      const t = make(RTCRtpTransceiver, this, kind, direction, track);
      t._sender._streams = streams;
      this._transceivers.push(t); this._wanted.push(t);
      this._wonder();
      return t;
    }
    addTrack(track, ...streams) {
      if (!(track instanceof MediaStreamTrack)) throw new TypeError('not a track');
      for (const s of streams) if (!(s instanceof MediaStream)) throw new TypeError('not a stream');
      if (this._closed) fail('InvalidStateError', 'the connection is closed');
      if (this._transceivers.some((t) => t._sender._track === track)) fail('InvalidAccessError', 'the track is sent already');
      return this.addTransceiver(track, { direction: 'sendrecv', streams })._sender;
    }
    removeTrack(sender) {
      if (!(sender instanceof RTCRtpSender)) throw new TypeError('not a sender');
      if (this._closed) fail('InvalidStateError', 'the connection is closed');
      if (sender._pc !== this) fail('InvalidAccessError', 'the sender is of another connection');
      if (sender._track) { sender._track = null; this._wonder(); }
    }
    getTransceivers() { return this._transceivers.slice(); }
    getSenders() { return this._transceivers.map((t) => t._sender); }
    getReceivers() { return this._transceivers.map((t) => t._receiver); }
    // -------- what has happened, in numbers
    getStats(selector) {
      return rejected(() => {
        if (selector !== undefined && selector !== null) {
          if (!(selector instanceof MediaStreamTrack)) throw new TypeError('not a track');
          if (!this._transceivers.some((t) => t._sender._track === selector || t._receiver._track === selector)) fail('InvalidAccessError', 'the track is not of this connection');
          return Promise.resolve(make(RTCStatsReport, []));
        }
        // The thread counts what goes over the wire; there is one until the connection is closed.
        if (!this._n || this._closed) return Promise.resolve(this._report(null));
        return new Promise((resolve) => { this._asking.push((e) => resolve(this._report(e))); this._tell({ op: 'stats' }); });
      })();
    }
    _report(wire) {
        const timestamp = performance.timeOrigin + performance.now(), list = [{ id: 'P', timestamp, type: 'peer-connection', dataChannelsOpened: this._openedCount, dataChannelsClosed: this._closedCount }];
        for (const ch of this._channels) {
          if (ch._o.id === null) continue;
          list.push({ id: 'D' + ch._o.id, timestamp, type: 'data-channel', label: ch._o.label, protocol: ch._o.protocol, dataChannelIdentifier: ch._o.id, state: ch._state, messagesSent: ch._count.sent, bytesSent: ch._count.sentBytes, messagesReceived: ch._count.got, bytesReceived: ch._count.gotBytes });
        }
        if (this._opened) {
          const cert = this._certificate();
          list.push({ id: 'CF', timestamp, type: 'certificate', fingerprint: cert.fingerprint, fingerprintAlgorithm: 'sha-256', base64Certificate: cert.der });
          const t = { id: 'T', timestamp, type: 'transport', dtlsState: this._dtlsState, iceState: this._iceState, iceRole: this._ice.role, iceLocalUsernameFragment: this._ufrag, localCertificateId: 'CF' };
          if (this._client !== null) t.dtlsRole = this._client ? 'client' : 'server';
          if (this._dtlsState === 'connected') { t.tlsVersion = 'FEFD'; }
          // Of the way chosen, the addresses are not told: the page has no business knowing them.
          if (wire) Object.assign(t, { bytesSent: wire.bytesSent, packetsSent: wire.packetsSent, bytesReceived: wire.bytesReceived, packetsReceived: wire.packetsReceived });
          if (this._pair) {
            t.selectedCandidatePairId = 'CP';
            const pair = { id: 'CP', timestamp, type: 'candidate-pair', transportId: 'T', localCandidateId: 'L', remoteCandidateId: 'R', state: 'succeeded', nominated: true };
            if (wire) { Object.assign(pair, { bytesSent: wire.bytesSent, packetsSent: wire.packetsSent, bytesReceived: wire.bytesReceived, packetsReceived: wire.packetsReceived, requestsSent: wire.asked, responsesReceived: wire.answers }); if (wire.trip !== null) pair.currentRoundTripTime = wire.trip; }
            list.push(pair, { id: 'L', timestamp, type: 'local-candidate', transportId: 'T', candidateType: 'host', protocol: 'udp', port: this._pair.port },
              { id: 'R', timestamp, type: 'remote-candidate', transportId: 'T', candidateType: this._far(wire ? wire.far : this._pair.far).type, protocol: 'udp', port: this._pair.farPort });
          }
          list.push(t);
        }
        return make(RTCStatsReport, list);
    }
    // -------- the end
    close() {
      if (this._closed) return;
      this._closed = true;
      this._signaling = 'closed';
      for (const t of this._transceivers.slice()) { t._stopped = true; t._receiver._track._state = 'ended'; }
      const open = Array.from(this._channels);
      for (const ch of open) ch._state = 'closed';
      this._channels.clear();
      if (open.length) later(() => { for (const ch of open) { this._closedCount++; fire(ch, 'close'); } });
      if (this._sctp) this._sctp._state = 'closed';
      if (this._dtls) { this._dtls._state = 'closed'; this._ice._state = 'closed'; }
      this._iceState = 'closed'; this._state = 'closed';
      if (this._n) N.say(this._n, 'text', '{"op":"stop"}');
      this._waiting.length = 0;
      for (const f of this._asking.splice(0)) f(null);
    }
  }
  // A description as scripts see it: the same object until the description changes.
  const shown = (d) => { if (!d) return null; if (!d.seen) Object.defineProperty(d, 'seen', { value: new RTCSessionDescription({ type: d.type, sdp: d.sdp }) }); return d.seen; };
  handlerProp(RTCPeerConnection, ['negotiationneeded', 'icecandidate', 'icecandidateerror', 'signalingstatechange', 'iceconnectionstatechange', 'icegatheringstatechange', 'connectionstatechange', 'track', 'datachannel']);
  Object.assign(made, { RTCPeerConnection, RTCSessionDescription, RTCIceCandidate, RTCDataChannel, RTCDataChannelEvent, RTCPeerConnectionIceEvent, RTCPeerConnectionIceErrorEvent, RTCCertificate,
    RTCSctpTransport, RTCDtlsTransport, RTCIceTransport, RTCIceCandidatePair, RTCRtpTransceiver, RTCRtpSender, RTCRtpReceiver, RTCTrackEvent, RTCStatsReport, RTCError, RTCErrorEvent,
    MediaStream, MediaStreamTrack, MediaStreamTrackEvent, MediaDevices, MediaDeviceInfo, InputDeviceInfo, OverconstrainedError, mediaDevices: make(MediaDevices) });
});
