//! WebRTC as a page's scripts see it: the tests ask a page with a running engine.

use crate::font::Fonts;
use crate::net::Net;
use crate::page::Page;
use std::time::{Duration, Instant};

struct Asked(Net, Fonts, Page);

fn page(at: &str) -> Asked {
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let url = url::Url::parse(at).unwrap();
    let page = Page::build(&url, "<!DOCTYPE html><title></title><body><script></script>", &mut net, &mut fonts, 800.0, 600.0, true);
    Asked(net, fonts, page)
}

impl Asked {
    /// What an expression comes to, as JSON; or what it threw.
    #[track_caller]
    fn ask(&mut self, expr: &str) -> String {
        let Asked(net, fonts, page) = self;
        page.ask(&format!("(() => {{ try {{ return JSON.stringify({expr}) }} catch (e) {{ return 'threw ' + (e && e.name) }} }})()"), net, fonts)
    }

    /// Let the page live (timers, promises, what its threads say) until something is so.
    #[track_caller]
    fn until(&mut self, what: &str, seconds: u64) {
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            let Asked(net, fonts, page) = self;
            page.pump(net, fonts, 0.0, 800.0, 600.0);
            if self.ask(what) == "true" {
                return;
            }
            assert!(Instant::now() < end, "it never came to be that {what}: {}", self.ask("globalThis.log"));
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}

#[test]
fn a_peer_connection_says_what_it_was_told_and_refuses_what_makes_no_sense() {
    let mut p = page("https://site.example/");
    assert_eq!(p.ask("[typeof RTCPeerConnection, RTCPeerConnection.length, 'RTCDataChannel' in window, typeof navigator.mediaDevices.getUserMedia]"), r#"["function",0,true,"function"]"#);
    p.ask("(globalThis.pc = new RTCPeerConnection({ iceServers: [{ urls: 'stun:stun.example.org' }, { urls: ['turn:turn.example.org:3479?transport=tcp'], username: 'u', credential: 'c' }], iceCandidatePoolSize: 2 }), 0)");
    assert_eq!(p.ask("[pc.signalingState, pc.iceGatheringState, pc.iceConnectionState, pc.connectionState, pc.localDescription, pc.remoteDescription, pc.canTrickleIceCandidates, pc.sctp]"), r#"["stable","new","new","new",null,null,null,null]"#);
    assert_eq!(p.ask("(globalThis.c = pc.getConfiguration(), [c.iceServers, c.iceTransportPolicy, c.bundlePolicy, c.rtcpMuxPolicy, c.iceCandidatePoolSize, c.certificates.length])"),
        r#"[[{"urls":["stun:stun.example.org"]},{"credential":"c","urls":["turn:turn.example.org:3479?transport=tcp"],"username":"u"}],"all","balanced","require",2,0]"#);
    // Web IDL's errors, then the standard's own.
    let throws = |p: &mut Asked, code: &str| p.ask(&format!("(() => {{ {code}; return 'nothing' }})()"));
    for (code, name) in [
        ("new RTCPeerConnection({ iceServers: null })", "TypeError"), ("new RTCPeerConnection({ iceServers: [{}] })", "TypeError"), ("new RTCPeerConnection({ iceTransportPolicy: 'none' })", "TypeError"),
        ("new RTCPeerConnection({ iceCandidatePoolSize: 256 })", "TypeError"), ("new RTCPeerConnection({ certificates: [null] })", "TypeError"), ("new RTCPeerConnection({ iceServers: [{ urls: [] }] })", "SyntaxError"),
        ("new RTCPeerConnection({ iceServers: [{ urls: 'http://example.org' }] })", "SyntaxError"), ("new RTCPeerConnection({ iceServers: [{ urls: 'stun:example.org?transport=udp' }] })", "SyntaxError"),
        ("new RTCPeerConnection({ iceServers: [{ urls: 'turn:example.org' }] })", "InvalidAccessError"), ("pc.setConfiguration({ bundlePolicy: 'max-bundle' })", "InvalidModificationError"),
        ("pc.createDataChannel('x', { maxRetransmits: 1, maxPacketLifeTime: 1 })", "TypeError"), ("pc.createDataChannel('x', { id: 65536 })", "TypeError"), ("pc.createDataChannel('x', { negotiated: true })", "TypeError"),
        ("pc.createDataChannel('x', { negotiated: true, id: 65535 })", "TypeError"), ("pc.createDataChannel('x'.repeat(65536))", "TypeError"), ("new RTCIceCandidate({ candidate: 'x' })", "TypeError"),
        ("new RTCSessionDescription({ type: 'bogus' })", "TypeError"), ("new RTCDataChannel()", "TypeError"), ("pc.addTransceiver('text')", "TypeError"), ("new RTCError({}, 'x')", "TypeError"),
    ] {
        assert_eq!(throws(&mut p, code), format!("threw {name}"), "{code}");
    }
    // A channel before there is any connection, and one agreed on beforehand; the same id twice is refused.
    assert_eq!(p.ask("(globalThis.log = [], pc.onnegotiationneeded = () => log.push('needed'), globalThis.ch = pc.createDataChannel('chat\\ud800', { ordered: null, protocol: 'p' }), [ch.label, ch.ordered, ch.protocol, ch.id, ch.readyState, ch.binaryType, ch.bufferedAmount, ch.maxRetransmits, ch.negotiated])"),
        r#"["chat�",false,"p",null,"connecting","arraybuffer",0,null,false]"#);
    assert_eq!(p.ask("(globalThis.fixed = pc.createDataChannel('fixed', { negotiated: true, id: 7, maxRetransmits: 3 }), [fixed.id, fixed.negotiated, fixed.maxRetransmits])"), "[7,true,3]");
    assert_eq!(throws(&mut p, "pc.createDataChannel('again', { negotiated: true, id: 7 })"), "threw OperationError");
    assert_eq!(throws(&mut p, "ch.send('too soon')"), "threw InvalidStateError");
    // A candidate is read as its grammar says; what cannot be read leaves the parts empty.
    assert_eq!(p.ask("(globalThis.cand = new RTCIceCandidate({ candidate: 'candidate:1 1 udp 2113937151 192.0.2.1 5000 typ srflx raddr 10.0.0.1 rport 8 generation 0 ufrag abcd', sdpMid: 'a', usernameFragment: 'u' }), [cand.foundation, cand.component, cand.protocol, cand.priority, cand.address, cand.port, cand.type, cand.tcpType, cand.relatedAddress, cand.relatedPort, cand.usernameFragment, cand.sdpMLineIndex, Object.keys(cand.toJSON())])"),
        r#"["1","rtp","udp",2113937151,"192.0.2.1",5000,"srflx",null,"10.0.0.1",8,"u",null,["candidate","sdpMid","sdpMLineIndex","usernameFragment"]]"#);
    assert_eq!(p.ask("(globalThis.odd = new RTCIceCandidate({ candidate: 'nonsense', sdpMLineIndex: 0 }), [odd.candidate, odd.foundation, odd.port, odd.type])"), r#"["nonsense",null,null,null]"#);
    assert_eq!(p.ask("new RTCIceCandidate({ candidate: 'a=candidate:1 1 udp 5 192.0.2.1 5000 typ host', sdpMLineIndex: 0 }).foundation"), "null");
    // An offer: data channels as a medium, the transceiver's as one that is turned down, since no codec is spoken.
    p.until("log.includes('needed')", 20);
    p.ask("(globalThis.tr = pc.addTransceiver('audio'), pc.onsignalingstatechange = () => log.push(pc.signalingState), pc.createOffer().then(o => { globalThis.offer = o; return pc.setLocalDescription(o) }).then(() => log.push('set'), e => log.push('failed ' + e)), 0)");
    p.until("log.includes('set')", 20);
    assert_eq!(p.ask("log.slice(0, 3)"), r#"["needed","have-local-offer","set"]"#);
    let offer = p.ask("offer.sdp");
    assert!(offer.contains(r"m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\nc=IN IP4 0.0.0.0\r\na=ice-ufrag:") && offer.contains(r"\r\na=setup:actpass\r\na=mid:0\r\na=sctp-port:5000\r\na=max-message-size:262144\r\nm=audio 0 UDP/TLS/RTP/SAVPF 0\r\nc=IN IP4 0.0.0.0\r\na=mid:1\r\na=inactive\r\n"), "{offer}");
    assert!(offer.contains(r"a=group:BUNDLE 0\r\n") && offer.contains("a=fingerprint:sha-256 "), "{offer}");
    assert_eq!(p.ask("[offer instanceof RTCSessionDescription, pc.signalingState, pc.pendingLocalDescription.type, pc.currentLocalDescription, pc.localDescription === pc.localDescription, RTCRtpSender.getCapabilities('audio'), RTCRtpSender.getCapabilities('text')]"),
        r#"[false,"have-local-offer","offer",null,true,{"codecs":[],"headerExtensions":[]},null]"#);
    // What was not made here is not set; what cannot be read says on which line.
    p.ask("(pc.setLocalDescription({ type: 'offer', sdp: offer.sdp + 'a=x\\r\\n' }).catch(e => log.push(e.name)), pc.setRemoteDescription({ type: 'answer', sdp: 'v=0\\r\\nnonsense' }).catch(e => log.push([e.name, e.errorDetail, e.sdpLineNumber, e instanceof RTCError].join())), pc.setLocalDescription({ type: 'answer' }).catch(e => log.push(e.name)), pc.addIceCandidate({ candidate: 'candidate:1 1 udp 1 192.0.2.1 5000 typ host', sdpMid: '0' }).catch(e => log.push(e.name)), 0)");
    p.until("log.length >= 7", 20);
    assert_eq!(p.ask("log.slice(3, 7)"), r#"["InvalidModificationError","OperationError,sdp-syntax-error,2,true","InvalidStateError","InvalidStateError"]"#);
    // Taken back, the offer may still be set by its text.
    p.ask("(pc.setLocalDescription({ type: 'rollback' }).then(() => pc.setLocalDescription(offer)).then(() => log.push('once more'), e => log.push('not once more ' + e)), 0)");
    p.until("log.includes('once more')", 20);
    // Taken back, it is as it was; closed, it says so and makes nothing more.
    p.ask("(pc.setLocalDescription({ type: 'rollback' }).then(() => log.push('back')), 0)");
    p.until("log.includes('back')", 20);
    assert_eq!(p.ask("[pc.signalingState, pc.pendingLocalDescription]"), r#"["stable",null]"#);
    assert_eq!(p.ask("(pc.close(), pc.close(), [pc.signalingState, pc.iceConnectionState, pc.connectionState, ch.readyState, tr.stopped])"), r#"["closed","closed","closed","closed",true]"#);
    assert_eq!(throws(&mut p, "pc.createDataChannel('late')"), "threw InvalidStateError");
    p.ask("(pc.createOffer().catch(e => log.push('offer ' + e.name)), 0)");
    p.until("log.includes('offer InvalidStateError')", 20);
    // There is no camera, and none is made up.
    p.ask("(navigator.mediaDevices.getUserMedia({ video: true }).catch(e => log.push('camera ' + e.name)), navigator.mediaDevices.getUserMedia({}).catch(e => log.push('nothing ' + e.name)), navigator.mediaDevices.getDisplayMedia().catch(e => log.push('screen ' + e.name)), navigator.mediaDevices.enumerateDevices().then(d => log.push('devices ' + d.length)), 0)");
    p.until("log.includes('devices 0')", 20);
    assert_eq!(p.ask("log.slice(-4)"), r#"["camera NotFoundError","nothing TypeError","screen NotAllowedError","devices 0"]"#);
    assert_eq!(p.ask("(globalThis.ms = new MediaStream(), [ms.active, ms.getTracks().length, ms.id.length])"), "[false,0,36]");
    assert_eq!(throws(&mut p, "new MediaStreamTrack()"), "threw TypeError");
}

/// Two connections in one page, joined as a page would join them through its own signalling.
const JOIN: &str = "(globalThis.log = [], globalThis.got = {}, globalThis.a = new RTCPeerConnection(), globalThis.b = new RTCPeerConnection(), \
    a.onicecandidate = e => { log.push('a found ' + (e.candidate && e.candidate.candidate)); b.addIceCandidate(e.candidate).catch(x => log.push('b refused: ' + x)) }, \
    b.onicecandidate = e => { a.addIceCandidate(e.candidate).catch(x => log.push('a refused: ' + x)) }, \
    a.onconnectionstatechange = () => log.push('a ' + a.connectionState), \
    globalThis.chat = a.createDataChannel('chat', { protocol: 'p' }), globalThis.fast = a.createDataChannel('fast', { ordered: false, maxRetransmits: 0 }), \
    globalThis.heard = [], globalThis.said = [], chat.onmessage = e => said.push(e.data), \
    b.ondatachannel = e => { const c = e.channel; got[c.label] = c; log.push('b has ' + c.label + ' ' + c.readyState); c.onmessage = m => heard.push(typeof m.data === 'string' ? m.data : m.data instanceof Blob ? 'blob ' + m.data.size : Array.from(new Uint8Array(m.data)).slice(0, 4).join() + ' of ' + m.data.byteLength) }, \
    (async () => { const offer = await a.createOffer(); await a.setLocalDescription(offer); await b.setRemoteDescription(offer); const answer = await b.createAnswer(); await b.setLocalDescription(answer); await a.setRemoteDescription(answer); log.push('agreed') })().catch(e => log.push('failed: ' + e)), 0)";

#[test]
fn two_connections_in_a_page_open_channels_and_talk() {
    let mut p = page("https://site.example/");
    p.ask(JOIN);
    p.until("log.includes('agreed')", 20);
    // The one that offered numbers its channels as the server of the handshake does; the address
    // of this machine is told to the page only as a name.
    // (On a quick machine the two may be joined by now.)
    assert_eq!(p.ask("[chat.id, fast.id, ['connecting', 'connected'].includes(a.sctp.state), a.sctp.maxMessageSize, a.canTrickleIceCandidates, b.canTrickleIceCandidates, a.signalingState, b.signalingState]"), r#"[1,3,true,262144,true,true,"stable","stable"]"#);
    if crate::net::proxy().is_some() {
        // Through a go-between nothing is sent around it: nothing is found, and nothing connects.
        p.until("a.iceGatheringState === 'complete'", 20);
        assert_eq!(p.ask("[log.filter(l => l.startsWith('a found')), a.connectionState]"), r#"[["a found null"],"new"]"#);
        return;
    }
    p.until("chat.readyState === 'open' && fast.readyState === 'open' && got.chat && got.fast && a.iceGatheringState === 'complete'", 30);
    let found = p.ask("log.filter(l => l.startsWith('a found'))");
    assert!(found.contains(".local ") && found.ends_with(r#""a found null"]"#) && !found.contains("192.168.") && !found.contains("127.0.0.1") && !found.contains(" 10."), "{found}");
    assert!(p.ask("a.localDescription.sdp").contains(r".local ") && p.ask("b.remoteDescription.sdp").contains(r"a=end-of-candidates\r\n"));
    assert_eq!(p.ask("[log.includes('b has chat open'), got.chat.protocol, got.chat.ordered, got.chat.id, got.fast.ordered, got.fast.maxRetransmits, got.fast.id, a.connectionState, b.connectionState, a.iceConnectionState, a.sctp.state, a.sctp.transport.state, a.sctp.transport.iceTransport.state, a.sctp.transport.iceTransport.role]"),
        r#"[true,"p",true,1,false,0,3,"connected","connected","connected","connected","connected","connected","controlling"]"#);
    // Text and bytes both ways, nothing at all, a large message that goes in many pieces, and the channel that may lose.
    p.ask("(globalThis.big = new Uint8Array(200000).map((_, i) => i * 7), chat.send('gr\\u00fc\\u00dfe'), chat.send(new Uint8Array([1, 2, 3])), chat.send(''), chat.send(new Blob(['blob'])), chat.send(big), globalThis.queued = chat.bufferedAmount, fast.send('quick'), got.chat.binaryType = 'blob', got.chat.send('back'), got.chat.send(new Uint8Array(5).buffer), 0)");
    p.until("heard.length >= 6 && said.length >= 2 && chat.bufferedAmount === 0", 30);
    assert_eq!(p.ask("[heard.filter(h => h !== 'quick'), heard.includes('quick'), said[0], said[1].byteLength, queued]"), r#"[["grüße","blob 3","","blob 4","blob 200000"],true,"back",5,200014]"#);
    assert_eq!(p.ask("(() => { try { chat.send(new Uint8Array(262145)); return 'sent' } catch (e) { return e.name } })()"), r#""TypeError""#);
    // What is known of it all, in numbers; and no address among them.
    p.ask("(a.getStats().then(r => { globalThis.stats = Array.from(r.values()) }), 0)");
    p.until("!!globalThis.stats", 20);
    assert_eq!(p.ask("[stats.map(s => s.type).sort(), stats.find(s => s.type === 'candidate-pair').bytesSent > 200000, stats.find(s => s.type === 'remote-candidate').candidateType, stats.find(s => s.type === 'data-channel' && s.label === 'chat').bytesSent, stats.find(s => s.type === 'transport').dtlsState, JSON.stringify(stats).includes('address')]"),
        r#"[["candidate-pair","certificate","data-channel","data-channel","local-candidate","peer-connection","remote-candidate","transport"],true,"host",200014,"connected",false]"#);
    // One side starts over: both get new names, it is gathered again, and the channel lives on.
    p.ask("(globalThis.names = [a, b].map(c => c.localDescription.sdp.match(/ice-ufrag:(.*)/)[1]), a.onnegotiationneeded = async () => { log.push('again'); await a.setLocalDescription(); await b.setRemoteDescription(a.localDescription); await b.setLocalDescription(); await a.setRemoteDescription(b.localDescription); log.push('over') }, a.restartIce(), 0)");
    p.until("log.includes('over') && a.iceGatheringState === 'complete' && b.iceGatheringState === 'complete'", 30);
    p.ask("(heard.length = 0, chat.send('still here'), 0)");
    p.until("heard.length === 1", 30);
    assert_eq!(p.ask("[log.filter(l => l === 'again').length, [a, b].map((c, i) => c.localDescription.sdp.includes(names[i])), a.connectionState, a.sctp.transport.iceTransport.getSelectedCandidatePair() instanceof RTCIceCandidatePair]"), r#"[1,[false,false],"connected",true]"#);
    // One side closes a channel and both hear of it; then the connection, and all is closed.
    p.ask("(chat.onclose = () => log.push('chat closed'), got.chat.onclose = () => log.push('their chat closed'), got.fast.onclose = () => log.push('their fast closed'), chat.close(), 0)");
    p.until("log.includes('chat closed') && log.includes('their chat closed')", 30);
    assert_eq!(p.ask("[chat.readyState, got.chat.readyState, fast.readyState]"), r#"["closed","closed","open"]"#);
    p.ask("(got.fast.onerror = e => log.push(['broken', e.error.name, e.error.errorDetail, e.error.sctpCauseCode].join()), a.close(), 0)");
    p.until("log.includes('their fast closed') && b.sctp.state === 'closed'", 30);
    assert_eq!(p.ask("[a.connectionState, fast.readyState, got.fast.readyState, log.filter(l => l.startsWith('broken'))]"), r#"["closed","closed","closed",["broken,OperationError,sctp-failure,12"]]"#);
}

/// Two pages with nothing between them but what the test hands over, as a server would. Each has a
/// thread to itself, as tabs have.
#[test]
fn two_pages_talk_through_descriptions_carried_between_them() {
    if crate::net::proxy().is_some() {
        return;
    }
    fn start(at: &str) -> Asked {
        let mut p = page(at);
        p.ask("(globalThis.log = [], globalThis.pc = new RTCPeerConnection(), globalThis.use = c => { globalThis.ch = c; c.onmessage = e => log.push(e.data); c.onclose = () => log.push('closed') }, pc.ondatachannel = e => use(e.channel), 0)");
        p
    }
    let ((to_b, offers), (to_a, answers)) = (std::sync::mpsc::channel::<String>(), std::sync::mpsc::channel::<String>());
    let other = std::thread::spawn(move || {
        let mut b = start("https://two.example/");
        let offer = offers.recv().unwrap();
        b.ask(&format!("(pc.setRemoteDescription({offer}).then(() => pc.setLocalDescription()).catch(e => log.push('' + e)), 0)"));
        b.until("pc.iceGatheringState === 'complete' && pc.signalingState === 'stable'", 60);
        to_a.send(b.ask("pc.localDescription")).unwrap();
        b.until("!!globalThis.ch && ch.readyState === 'open'", 60);
        b.ask("(ch.send('from two'), 0)");
        b.until("log.includes('from one')", 60);
        // The other page goes away without a word: this one hears that it has.
        b.until("log.includes('closed')", 60);
    });
    let mut a = start("https://one.example/");
    a.ask("(use(pc.createDataChannel('over')), pc.setLocalDescription().catch(e => log.push('' + e)), 0)");
    a.until("pc.iceGatheringState === 'complete'", 60);
    to_b.send(a.ask("pc.localDescription")).unwrap();
    let answer = answers.recv().unwrap();
    a.ask(&format!("(pc.setRemoteDescription({answer}).catch(e => log.push('' + e)), 0)"));
    a.until("ch.readyState === 'open'", 60);
    a.ask("(ch.send('from one'), 0)");
    a.until("log.includes('from two') && ch.bufferedAmount === 0", 60);
    drop(a);
    // As when a tab closes, its thread's loads end with it.
    crate::loads::new_page();
    other.join().unwrap();
}

/// Whoever answers with another certificate than its description promised is not talked to.
#[test]
fn a_connection_whose_certificate_was_not_promised_fails() {
    if crate::net::proxy().is_some() {
        return;
    }
    let mut p = page("https://site.example/");
    let changed = JOIN.replace("await a.setRemoteDescription(answer)", "await a.setRemoteDescription({ type: 'answer', sdp: answer.sdp.replace(/(a=fingerprint:sha-256 )(..)/, (_, x, y) => x + (y === '00' ? '01' : '00')) })");
    p.ask(&changed);
    p.until("a.connectionState === 'failed' && chat.readyState === 'closed'", 30);
    assert_eq!(p.ask("[a.sctp.transport.state, heard.length, said.length]"), r#"["failed",0,0]"#);
}

/// Another browser offers audio beside its data, all in one bundle: the data is taken up, and the
/// audio, whose way it shares, with nothing sent in it.
#[test]
fn data_is_taken_up_from_a_bundle_whose_audio_stays_silent() {
    let mut p = page("http://site.example/");
    let print = vec!["AB"; 32].join(":");
    let transport = format!("a=ice-ufrag:abcd\\r\\na=ice-pwd:aaaaaaaaaaaaaaaaaaaaaaaa\\r\\na=fingerprint:sha-256 {print}\\r\\na=setup:actpass\\r\\n");
    let sdp = format!("v=0\\r\\no=- 1 2 IN IP4 127.0.0.1\\r\\ns=-\\r\\nt=0 0\\r\\na=group:BUNDLE 0 1\\r\\nm=audio 9 UDP/TLS/RTP/SAVPF 111\\r\\nc=IN IP4 0.0.0.0\\r\\na=rtcp-mux\\r\\n{transport}a=mid:0\\r\\na=recvonly\\r\\nm=application 0 UDP/DTLS/SCTP webrtc-datachannel\\r\\nc=IN IP4 0.0.0.0\\r\\na=bundle-only\\r\\n{transport}a=mid:1\\r\\na=sctp-port:5000\\r\\n");
    p.ask(&format!("(globalThis.log = [], globalThis.pc = new RTCPeerConnection(), pc.setRemoteDescription({{ type: 'offer', sdp: '{sdp}' }}).then(() => pc.setLocalDescription()).then(() => log.push('set'), e => log.push('' + e)), 0)"));
    p.until("log.length > 0", 20);
    assert_eq!(p.ask("[log, pc.localDescription.sdp.match(/^(m=\\S+ \\d+|a=group.*|a=mid.*|a=setup.*)/gm), pc.sctp && pc.sctp.maxMessageSize]"), r#"[["set"],["a=group:BUNDLE 0 1","m=audio 9","a=setup:active","a=mid:0","m=application 9","a=setup:active","a=mid:1"],65536]"#);
}

#[test]
fn a_page_that_is_not_secure_is_not_told_where_this_machine_is() {
    let mut p = page("http://site.example/");
    p.ask(JOIN);
    p.until("a.iceGatheringState === 'complete' && b.iceGatheringState === 'complete'", 30);
    assert_eq!(p.ask("[log.filter(l => l.startsWith('a found')), a.localDescription.sdp.includes('a=candidate'), a.localDescription.sdp.includes('a=end-of-candidates')]"), r#"[["a found null"],false,true]"#);
    // And with only relays wanted, of which there are none, nothing is opened at all.
    p.ask("(globalThis.r = new RTCPeerConnection({ iceTransportPolicy: 'relay' }), r.createDataChannel('x'), r.onicecandidate = e => log.push('r found ' + e.candidate), r.setLocalDescription(), 0)");
    p.until("r.iceGatheringState === 'complete'", 30);
    assert_eq!(p.ask("[log.filter(l => l.startsWith('r found')), r.localDescription.type, r.iceConnectionState]"), r#"[["r found null"],"offer","new"]"#);
}
