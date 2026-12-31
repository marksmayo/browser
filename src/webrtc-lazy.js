// WebRTC's names. What is behind them (webrtc.js) is read the first time a page asks for one, so
// that pages that never do pay only for these few lines.
(function (g) {
  'use strict';
  const inner = g.__inner, rtc = g.__rtc, load = g.__rtcLoad;
  delete g.__rtc; delete g.__rtcLoad;
  const names = ['RTCPeerConnection', 'RTCSessionDescription', 'RTCIceCandidate', 'RTCDataChannel', 'RTCDataChannelEvent', 'RTCPeerConnectionIceEvent', 'RTCPeerConnectionIceErrorEvent',
    'RTCCertificate', 'RTCSctpTransport', 'RTCDtlsTransport', 'RTCIceTransport', 'RTCIceCandidatePair', 'RTCRtpTransceiver', 'RTCRtpSender', 'RTCRtpReceiver', 'RTCTrackEvent', 'RTCStatsReport', 'RTCError', 'RTCErrorEvent',
    'MediaStream', 'MediaStreamTrack', 'MediaStreamTrackEvent', 'MediaDevices', 'MediaDeviceInfo'];
  let made = null;
  const all = () => {
    if (!made) {
      made = {};
      g.__inner = Object.assign({ rtc, made }, inner);
      try { load(); } finally { delete g.__inner; }
      for (const k of names) if (Object.getOwnPropertyDescriptor(g, k) && Object.getOwnPropertyDescriptor(g, k).get) inner.def(g, k, made[k]);
    }
    return made;
  };
  for (const k of names) {
    const d = { configurable: true, enumerable: false, get() { return all()[k]; }, set(v) { inner.def(this, k, v); } };
    Object.defineProperty(g, k, d);
    inner.platform.push([k, d]);
  }
  Object.defineProperty(g.navigator, 'mediaDevices', { configurable: true, enumerable: true, get() { return all().mediaDevices; } });
})(globalThis);
