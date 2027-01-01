// WebRTC's names. What is behind them (webrtc.js) is read the first time a page asks for one, so
// that pages that never do pay only for these few lines.
(function (g) {
  'use strict';
  const inner = g.__inner;
  const names = ['RTCPeerConnection', 'RTCSessionDescription', 'RTCIceCandidate', 'RTCDataChannel', 'RTCDataChannelEvent', 'RTCPeerConnectionIceEvent', 'RTCPeerConnectionIceErrorEvent',
    'RTCCertificate', 'RTCSctpTransport', 'RTCDtlsTransport', 'RTCIceTransport', 'RTCIceCandidatePair', 'RTCRtpTransceiver', 'RTCRtpSender', 'RTCRtpReceiver', 'RTCTrackEvent', 'RTCStatsReport', 'RTCError', 'RTCErrorEvent',
    'MediaStream', 'MediaStreamTrack', 'MediaStreamTrackEvent', 'OverconstrainedError', ...(g.isSecureContext ? ['MediaDevices', 'MediaDeviceInfo', 'InputDeviceInfo'] : [])];
  let made = null;
  const all = () => {
    if (!made) {
      made = {};
      inner.N.rtcLoad()(g, inner, made);
      for (const k of names) if (Object.getOwnPropertyDescriptor(g, k) && Object.getOwnPropertyDescriptor(g, k).get) inner.def(g, k, made[k]);
    }
    return made;
  };
  for (const k of names) {
    const d = { configurable: true, enumerable: false, get() { return all()[k]; }, set(v) { inner.def(this, k, v); } };
    Object.defineProperty(g, k, d);
    inner.platform.push([k, d]);
  }
  // Only pages nobody could have tampered with on the way may ask for a microphone.
  if (g.isSecureContext) Object.defineProperty(g.navigator, 'mediaDevices', { configurable: true, enumerable: true, get() { return all().mediaDevices; } });
})(globalThis);
