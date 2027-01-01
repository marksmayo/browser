//! Web Audio, media elements and the microphone as a page's scripts see them. Nothing here makes a
//! noise or listens to anything: in tests there are no devices.

use crate::font::Fonts;
use crate::net::Net;
use crate::page::Page;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

struct Asked(Net, Fonts, Page);

fn page(at: &str, body: &str) -> Asked {
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let url = url::Url::parse(at).unwrap();
    let start = "<!DOCTYPE html><title></title><body><script>var log = [], out = null; const said = (p) => p.then((v) => { out = v; }, (e) => { out = String(e && e.name || e); });
        const tone = (rate, seconds, f) => { const n = rate * seconds, v = new DataView(new ArrayBuffer(44 + n * 2)); const t = (at, s) => [...s].forEach((c, i) => v.setUint8(at + i, c.charCodeAt(0)));
          t(0, 'RIFF'); v.setUint32(4, 36 + n * 2, true); t(8, 'WAVEfmt '); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, rate, true); v.setUint32(28, rate * 2, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true);
          t(36, 'data'); v.setUint32(40, n * 2, true); for (let i = 0; i < n; i++) v.setInt16(44 + i * 2, f(i / n) * 32767, true); return v.buffer; };</script>";
    let page = Page::build(&url, &format!("{start}{body}"), &mut net, &mut fonts, 800.0, 600.0, true);
    Asked(net, fonts, page)
}

impl Asked {
    /// What an expression comes to, as JSON; or what it threw.
    #[track_caller]
    fn ask(&mut self, expr: &str) -> String {
        let Asked(net, fonts, page) = self;
        page.ask(&format!("(() => {{ try {{ return JSON.stringify({expr}) }} catch (e) {{ return 'threw ' + (e && e.name) }} }})()"), net, fonts)
    }

    /// Let the page live until something is so.
    #[track_caller]
    fn until(&mut self, what: &str) {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let Asked(net, fonts, page) = self;
            page.pump(net, fonts, 0.0, 800.0, 600.0);
            if self.ask(what) == "true" {
                return;
            }
            assert!(Instant::now() < end, "it never came to be that {what}: {} {}", self.ask("log"), self.ask("out"));
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    /// What a promise comes to.
    #[track_caller]
    fn wait(&mut self, promise: &str) -> String {
        let started = self.ask(&format!("(out = null, said((async () => {{ {promise} }})()), 0)"));
        assert_eq!(started, "0", "{promise}");
        self.until("out !== null");
        self.ask("out")
    }
}

/// A server of a few files: for the modules of worklets, which are got on a thread of their own.
fn serve(files: &'static [(&'static str, &'static str, &'static str)]) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { return };
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = head.split(' ').nth(1).unwrap_or("/");
            let (status, kind, body) = files.iter().find(|f| f.0 == path).map_or(("404 Not Found", "text/plain", ""), |f| ("200 OK", f.1, f.2));
            let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    at
}

#[test]
fn a_graph_is_rendered_as_it_was_planned() {
    let mut p = page("https://site.example/", "");
    // A ramp through a gain that follows a plan, one connected to another's parameter, and the whole as a buffer.
    assert_eq!(p.wait("const c = new OfflineAudioContext(2, 4800, 48000), k = new ConstantSourceNode(c, { offset: 0.5 }), g = c.createGain(), m = c.createConstantSource();
        m.offset.value = 0.25; m.connect(g.gain); g.gain.setValueAtTime(0, 0); g.gain.linearRampToValueAtTime(1, 0.1); k.connect(g).connect(c.destination); k.start(0.05); k.stop(0.075); m.start();
        k.onended = () => log.push('ended'); c.onstatechange = () => log.push(c.state); c.oncomplete = (e) => log.push(e.renderedBuffer.length);
        const b = await c.startRendering(), d = b.getChannelData(0); return [b.numberOfChannels, b.duration, d[2399], +d[2400].toFixed(4), +d[3000].toFixed(4), d[3600], b.getChannelData(1)[3000] === d[3000]];"),
        "[2,0.1,0,0.375,0.4375,0,true]");
    p.until("log.length === 4");
    assert_eq!(p.ask("log.map(String).sort()"), r#"["4800","closed","ended","running"]"#);
    // Every kind of node can be made, both ways, and has sound go through it.
    assert_eq!(p.wait("const c = new OfflineAudioContext(1, 1024, 48000), b = c.createBuffer(1, 64, 48000); b.getChannelData(0).fill(0.5);
        const s = new AudioBufferSourceNode(c, { buffer: b, loop: true }), o = new OscillatorNode(c, { type: 'triangle' }), all = [c.createBiquadFilter(), new DelayNode(c, { delayTime: 0.001 }), c.createIIRFilter([1], [1, -0.5]), new WaveShaperNode(c, { curve: [-1, 0, 1], oversample: '2x' }),
          c.createDynamicsCompressor(), new StereoPannerNode(c, { pan: 0.5 }), new PannerNode(c, { panningModel: 'HRTF', positionX: 1 }), new ConvolverNode(c, { buffer: b }), c.createAnalyser(), c.createChannelSplitter(2), c.createChannelMerger(2)];
        let at = s; for (const n of all) at = at.connect(n); at.connect(c.destination); o.setPeriodicWave(c.createPeriodicWave([0, 0], [0, 1])); o.connect(all[0].frequency); s.start(); o.start();
        const d = (await c.startRendering()).getChannelData(0), a = all[8], f = new Float32Array(a.frequencyBinCount), t = new Uint8Array(a.fftSize); a.getFloatFrequencyData(f); a.getByteTimeDomainData(t);
        const mag = new Float32Array(1); all[0].getFrequencyResponse(new Float32Array([0]), mag, new Float32Array(1));
        return [d.some((v) => v !== 0), d.every(Number.isFinite), f.some((v) => v > -100), t.some((v) => v !== 128), mag[0], all[4].reduction <= 0, o.type];"), r#"[true,true,true,true,1,true,"custom"]"#);
    // It can be stopped on the way, changed, and gone on with.
    assert_eq!(p.wait("const c = new OfflineAudioContext(1, 512, 48000), k = c.createConstantSource(); k.connect(c.destination); k.start(); const at = c.suspend(256 / 48000).then(() => { k.offset.value = 3; const t = c.currentTime * 48000; c.resume(); return t; });
        const d = (await c.startRendering()).getChannelData(0); return [Math.round(await at), d[255], d[256], k.offset.value];"), "[256,1,3,3]");
}

#[test]
fn what_makes_no_sense_is_refused_as_the_standard_says() {
    let mut p = page("https://site.example/", "");
    p.ask("(globalThis.c = new OfflineAudioContext(1, 128, 44100), globalThis.o = c.createOscillator(), 0)");
    for (code, name) in [
        ("new OfflineAudioContext(0, 1, 44100)", "NotSupportedError"), ("new OfflineAudioContext(1, 0, 44100)", "NotSupportedError"), ("new OfflineAudioContext(1, 1, 1)", "NotSupportedError"), ("new OfflineAudioContext()", "TypeError"),
        ("new AudioContext({ sampleRate: 1 })", "NotSupportedError"), ("new AudioContext({ latencyHint: 'none' })", "TypeError"), ("c.createBuffer(33, 1, 44100)", "NotSupportedError"), ("c.createBuffer(1, 1, 2999)", "NotSupportedError"),
        ("c.createDelay(180)", "NotSupportedError"), ("c.createScriptProcessor(100)", "IndexSizeError"), ("c.createChannelMerger(33)", "IndexSizeError"), ("c.createGain().gain.value = Infinity", "TypeError"),
        ("o.frequency.setValueAtTime(1, -1)", "RangeError"), ("o.stop()", "InvalidStateError"), ("(o.start(), o.start())", "InvalidStateError"), ("o.type = 'custom'", "InvalidStateError"), ("o.connect(c.destination, 1)", "IndexSizeError"),
        ("o.connect(new OfflineAudioContext(1, 1, 44100).destination)", "InvalidAccessError"), ("o.disconnect(c.destination)", "InvalidAccessError"), ("new AudioNode()", "TypeError"), ("new AudioParam()", "TypeError"), ("c.createIIRFilter([0], [1])", "InvalidStateError"),
        ("c.createPeriodicWave([0], [0])", "IndexSizeError"), ("o.channelCount = 0", "NotSupportedError"), ("c.createStereoPanner().channelCountMode = 'max'", "NotSupportedError"), ("new PannerNode(c, { coneOuterGain: 2 })", "InvalidStateError"),
        ("c.createWaveShaper().curve = new Float32Array(1)", "InvalidStateError"), ("o.frequency.setValueCurveAtTime([1], 0, 1)", "InvalidStateError"), ("o.frequency.exponentialRampToValueAtTime(0, 1)", "RangeError"),
    ] {
        assert_eq!(p.ask(&format!("(() => {{ {code}; return 'nothing' }})()")), format!("threw {name}"), "{code}");
    }
    assert_eq!(p.wait("return await c.decodeAudioData(new ArrayBuffer(9))"), r#""EncodingError""#);
    assert_eq!(p.wait("const f = tone(8000, 0.5, (t) => t), b = await new OfflineAudioContext(1, 1, 16000).decodeAudioData(f); return [b.length, b.sampleRate, f.byteLength, Math.abs(b.getChannelData(0)[4000] - 0.5) < 0.01]"), "[8000,16000,0,true]");
}

#[test]
fn a_context_waits_for_the_user_and_plays_on_from_there() {
    let mut p = page("https://site.example/", "");
    assert_eq!(p.ask("(globalThis.c = new AudioContext({ sampleRate: 48000 }), c.onstatechange = () => log.push(c.state), globalThis.s = c.createScriptProcessor(256, 1, 1), s.onaudioprocess = (e) => { log.push(e.inputBuffer.getChannelData(0)[255]); e.outputBuffer.getChannelData(0).fill(1); }, globalThis.k = c.createConstantSource(), k.connect(s).connect(c.destination), k.start(), c.resume(), [c.state, c.currentTime, c.sampleRate, c.baseLatency > 0, c.destination.maxChannelCount])"), r#"["suspended",0,48000,true,2]"#);
    // Nobody has touched the page: it stays as it is.
    for _ in 0..20 {
        p.2.pump(&mut p.0, &mut p.1, 0.0, 800.0, 600.0);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(p.ask("c.state"), r#""suspended""#);
    assert!(!crate::audio::playing());
    crate::audio::acted();
    assert_eq!(p.wait("await c.resume(); return [c.state, c.getOutputTimestamp().performanceTime >= 0]"), r#"["running",true]"#);
    assert!(crate::audio::playing());
    p.until("log.includes(1) && c.currentTime > 0.05");
    // What goes into a stream can be listened to again.
    assert_eq!(p.wait("const d = c.createMediaStreamDestination(), a = c.createAnalyser(), t = new Float32Array(2048); k.connect(d); c.createMediaStreamSource(d.stream).connect(a); for (let i = 0; i < 500; i++) { await new Promise((r) => setTimeout(r, 10)); a.getFloatTimeDomainData(t); if (t[2047] === 1) break; } return [d.stream.getAudioTracks()[0].readyState, t[2047]]"), r#"["live",1]"#);
    assert_eq!(p.wait("await c.suspend(); const t = c.currentTime; await new Promise((r) => setTimeout(r, 30)); const same = t === c.currentTime; await c.close(); while (log[log.length - 1] !== 'closed') await new Promise((r) => setTimeout(r, 5)); return [same, c.state, await c.resume().catch((e) => e.name), log.filter((l) => l !== 1)]"), r#"[true,"closed","InvalidStateError",["running","suspended","closed"]]"#);
    assert!(!crate::audio::playing());
}

const WORKLETS: &[(&str, &str, &str)] = &[
    ("/p.js", "text/javascript", "import { half } from './half.js';
        class P extends AudioWorkletProcessor {
          static get parameterDescriptors() { return [{ name: 'k', defaultValue: 2, minValue: 0, maxValue: 10 }, { name: 'slow', automationRate: 'k-rate' }]; }
          constructor(o) { super(); this.add = o.processorOptions.add; this.port.onmessage = (e) => this.port.postMessage([e.data, currentFrame, sampleRate, o.numberOfInputs]); }
          process(ins, outs, { k, slow }) { const [i] = ins[0], [o] = outs[0]; for (let n = 0; n < o.length; n++) o[n] = (i ? i[n] : 0) * k[k.length === 1 ? 0 : n] * half + this.add + slow[0]; return false; }
        }
        registerProcessor('p', P);
        registerProcessor('bad', class extends AudioWorkletProcessor { process() { throw new Error('oh'); } });
        registerProcessor('worse', class extends AudioWorkletProcessor { constructor() { super(); throw new Error('no'); } });"),
    ("/half.js", "text/javascript", "export const half = 0.5;"),
    ("/broken.js", "text/javascript", "throw new RangeError('mine')"),
];

#[test]
fn processors_run_on_the_thread_of_the_sound() {
    let at = serve(WORKLETS);
    let mut p = page(&format!("{at}/"), "");
    assert_eq!(p.wait("globalThis.c = new OfflineAudioContext(1, 1280, 48000); await c.audioWorklet.addModule('p.js'); await c.audioWorklet.addModule('/p.js');
        const k = new ConstantSourceNode(c, { offset: 3 }), n = globalThis.n = new AudioWorkletNode(c, 'p', { processorOptions: { add: 1 }, parameterData: { slow: 0.25 } }); k.start(); k.connect(n).connect(c.destination); n.parameters.get('k').setValueAtTime(4, 640 / 48000);
        const heard = new Promise((r) => { n.port.onmessage = (e) => r(e.data); }); n.port.postMessage('hello');
        const d = (await c.startRendering()).getChannelData(0); return [d[0], d[639], d[640], [...n.parameters.keys()], (await heard).filter((v, i) => i !== 1)]"), r#"[4.25,4.25,7.25,["k","slow"],["hello",48000,1]]"#);
    assert_eq!(p.wait("const c = new OfflineAudioContext(1, 1280, 48000); await c.audioWorklet.addModule('p.js'); const all = []; for (const k of ['bad', 'worse']) { const n = new AudioWorkletNode(c, k); n.onprocessorerror = (e) => all.push(k + ':' + e.message.slice(-2)); n.connect(c.destination); }
        const d = (await c.startRendering()).getChannelData(0); await new Promise((r) => setTimeout(r, 20)); return [all.sort(), d.every((v) => v === 0)]"), r#"[["bad:oh","worse:no"],true]"#);
    for (code, name) in [("new AudioWorkletNode(c, 'none')", "InvalidStateError"), ("new AudioWorkletNode(c, 'p', { numberOfInputs: 0, numberOfOutputs: 0 })", "NotSupportedError"), ("new AudioWorkletNode(c, 'p', { outputChannelCount: [1, 1] })", "IndexSizeError"), ("new AudioWorkletNode(c, 'p', { outputChannelCount: [0] })", "NotSupportedError"), ("new AudioWorklet()", "TypeError")] {
        assert_eq!(p.ask(&format!("(() => {{ {code}; return 'nothing' }})()")), format!("threw {name}"), "{code}");
    }
    assert_eq!(p.wait("const w = new OfflineAudioContext(1, 1, 48000).audioWorklet, e = []; for (const u of ['none.js', 'broken.js', 'http://[']) await w.addModule(u).catch((x) => e.push(x.name)); return e"), r#"["AbortError","RangeError","SyntaxError"]"#);
    // There are none where what runs could have been changed on the way.
    assert_eq!(page("http://site.example/", "").ask("[typeof AudioWorkletNode, typeof AudioContext, 'audioWorklet' in BaseAudioContext.prototype, 'mediaDevices' in navigator]"), r#"["undefined","function",false,false]"#);
}

#[test]
fn an_audio_element_plays_a_file_and_says_what_it_does() {
    let mut p = page("https://site.example/", "<audio id=a controls>none</audio><audio id=b><source type=audio/nothing src=x><source src='data:audio/wav,nonsense'></audio>");
    assert_eq!(p.ask("[a.paused, a.networkState, a.readyState, a.duration, a.canPlayType('audio/mpeg'), a.canPlayType('audio/ogg; codecs=\"opus\"'), a.canPlayType('audio/ogg; codecs=theora'), a.buffered.length, a.offsetWidth, a.offsetHeight, b.offsetWidth, a.shadowRoot, document.createElement('video').canPlayType('video/mp4')]"),
        r#"[true,0,0,null,"probably","probably","",0,300,54,0,null,""]"#);
    // AAC is not played, and nobody is told that it is.
    assert_eq!(p.ask("['audio/aac', 'audio/mp4', 'audio/x-m4a', 'audio/mp4; codecs=\"mp4a.40.2\"', 'audio/mp4; codecs=\"mp4a.67\"', 'audio/mp4; codecs=\"mp4a.6b\"', 'audio/mp4; codecs=opus', 'audio/flac'].map((t) => a.canPlayType(t))"), r#"["","","","","","probably","probably","probably"]"#);
    p.until("b.networkState === 3");
    p.ask("(['loadstart', 'durationchange', 'loadedmetadata', 'canplaythrough', 'play', 'playing', 'pause', 'seeking', 'seeked', 'ended', 'volumechange', 'ratechange', 'emptied', 'error'].forEach((k) => a.addEventListener(k, () => log.push(k))), globalThis.url = URL.createObjectURL(new Blob([tone(8000, 1, (t) => t)], { type: 'audio/wav' })), a.src = url, 0)");
    p.until("log.includes('canplaythrough')");
    assert_eq!(p.ask("[a.duration, a.readyState, a.networkState, a.error, a.seekable.end(0), a.currentSrc === url]"), "[1,4,1,null,1,true]");
    assert_eq!(p.wait("await a.play()"), r#""NotAllowedError""#);
    assert_eq!(p.ask("a.paused"), "true");
    crate::audio::acted();
    assert_eq!(p.wait("a.volume = 0.5; a.playbackRate = 2; await a.play(); return a.paused"), "false");
    assert!(crate::audio::playing());
    p.until("a.currentTime > 0.1");
    assert_eq!(p.ask("(a.pause(), a.currentTime = 0.9, [a.paused, a.currentTime, a.seeking, a.played.length])"), "[true,0.9,true,1]");
    p.until("log.includes('seeked')");
    p.ask("(a.play(), 0)");
    p.until("log.includes('ended')");
    assert_eq!(p.ask("[a.ended, a.paused, a.currentTime]"), "[true,true,1]");
    assert!(!crate::audio::playing());
    assert_eq!(p.ask("log.filter((l, i) => log.indexOf(l) === i)"), r#"["loadstart","durationchange","loadedmetadata","canplaythrough","volumechange","ratechange","play","playing","pause","seeking","seeked","ended"]"#);
    assert_eq!(p.wait("a.src = 'data:audio/wav,nonsense'; await new Promise((r) => { a.onerror = r; }); return [a.error.code, a.error instanceof MediaError, a.networkState, await a.play().catch((e) => e.name)]"), r#"[4,true,3,"NotSupportedError"]"#);
    for (code, name) in [("a.volume = 2", "IndexSizeError"), ("a.currentTime = NaN", "TypeError"), ("a.playbackRate = 100", "NotSupportedError"), ("a.buffered.end(5)", "IndexSizeError"), ("new MediaError()", "TypeError")] {
        assert_eq!(p.ask(&format!("(() => {{ {code}; return 'nothing' }})()")), format!("threw {name}"), "{code}");
    }
    // One taken out of the page falls silent; one that was never in it need not be. One is heard through a graph.
    assert_eq!(p.wait("const x = new Audio(url), c = new AudioContext(), n = c.createAnalyser(), t = new Float32Array(2048); x.loop = true; c.createMediaElementSource(x).connect(n); await x.play(); let most = 0; for (let i = 0; i < 500 && !most; i++) { await new Promise((r) => setTimeout(r, 10)); n.getFloatTimeDomainData(t); most = Math.max(...t); }
        document.body.append(x); x.remove(); await new Promise((r) => setTimeout(r, 20)); await c.close(); return [most > 0, x.paused, x.getAttribute('preload')]"), r#"[true,true,"auto"]"#);
}

#[test]
fn the_controls_of_an_audio_element_can_be_pressed() {
    let mut p = page("https://site.example/", "<style>body { margin: 0 } audio { display: block }</style><audio id=a controls></audio>");
    crate::audio::acted();
    p.ask("(a.src = URL.createObjectURL(new Blob([tone(8000, 60, (t) => 0)])), 0)");
    p.until("a.readyState === 4");
    let click = |p: &mut Asked, x: f32| {
        p.2.pointer_down(&mut p.0, &mut p.1, x, 27.0, 1);
        p.2.pointer_up(&mut p.0, &mut p.1, x, 27.0, 1);
    };
    click(&mut p, 27.0);
    assert_eq!(p.ask("a.paused"), "false");
    click(&mut p, 273.0);
    assert_eq!(p.ask("a.muted"), "true");
    click(&mut p, 27.0);
    assert_eq!(p.ask("a.paused"), "true");
}

#[test]
fn the_microphone_is_heard_only_with_leave() {
    let mut p = page("https://site.example/", "");
    crate::audio::acted();
    assert_eq!(p.wait("return await navigator.mediaDevices.enumerateDevices()"), "[]");
    assert_eq!(p.wait("return await navigator.mediaDevices.getUserMedia({ audio: true })"), r#""NotFoundError""#);
    assert_eq!(p.wait("return await navigator.mediaDevices.getUserMedia({})"), r#""TypeError""#);
    super::device::PRETEND.set(true);
    assert_eq!(p.wait("const s = globalThis.s = await navigator.mediaDevices.getUserMedia({ audio: true }), [t] = s.getAudioTracks(), [d] = await navigator.mediaDevices.enumerateDevices(); return [t.kind, t.label, t.readyState, t.muted, d.kind, d.deviceId.length, t.getSettings().deviceId === d.deviceId, d instanceof InputDeviceInfo]"),
        r#"["audio","Made-up microphone","live",false,"audioinput",64,true,true]"#);
    assert_eq!(super::mic::turned(), Some(true));
    assert_eq!(p.wait("const c = new AudioContext(), n = c.createAnalyser(), t = new Float32Array(2048), loud = async (yes) => { for (let i = 0; i < 500; i++) { await new Promise((r) => setTimeout(r, 10)); n.getFloatTimeDomainData(t); if (Math.max(...t) > 0.2 === yes) return true; } return false; };
        c.createMediaStreamSource(s).connect(n); const [t0] = s.getTracks(), a = await loud(true); t0.enabled = false; const b = await loud(false); t0.enabled = true; const e = await loud(true); const copy = t0.clone(); t0.stop(); copy.stop(); await c.close(); return [a, b, e, t0.readyState]"), r#"[true,true,true,"ended"]"#);
    assert_eq!(super::mic::turned(), Some(false), "the last to stop turns it off");
    assert_eq!(p.wait("return await navigator.mediaDevices.getUserMedia({ audio: { deviceId: { exact: 'x' } } })"), r#""OverconstrainedError""#);
    // A new page is heard nothing of by the one before, and a page that goes lets go of it.
    assert_eq!(p.wait("globalThis.s = await navigator.mediaDevices.getUserMedia({ audio: {} }); return s.active"), "true");
    assert_eq!(super::mic::turned(), Some(true));
    let _next = page("https://other.example/", "");
    assert_eq!(super::mic::turned(), Some(false));
    super::device::PRETEND.set(false);
}

#[test]
fn an_offline_context_can_be_rendered_in_pieces_and_closed() {
    let mut p = page("https://site.example/", "<iframe id=f srcdoc=''></iframe>");
    assert_eq!(p.wait("const c = new OfflineAudioContext({ length: 300, sampleRate: 8000 }), k = new ConstantSourceNode(c); k.connect(c.destination); k.start(); c.oncomplete = () => log.push('complete');
        const all = await Promise.all([c.startRendering(100), c.startRendering(128), c.startRendering()]).then((a) => a, (e) => e.name), late = await c.startRendering().catch((e) => e.name);
        return [all.map((b) => b.length + ':' + b.getChannelData(0).every((v) => v === 1)), late, c.state, c.length]"), r#"[["128:true","128:true","44:true"],"InvalidStateError","closed",300]"#);
    p.until("log[0] === 'complete'");
    assert_eq!(p.wait("const c = new OfflineAudioContext({ sampleRate: 8000 }), stop = c.suspend(0), b = c.startRendering(), ahead = c.suspend(1); await stop; const was = c.state, end = [c.close(), b, ahead, c.close()].map((q) => q.then(() => 'done', (e) => e.name)); return [c.length, was, await Promise.all(end), c.state, await c.resume().catch((e) => e.name)]"),
        r#"[null,"suspended",["done","AbortError","InvalidStateError","InvalidStateError"],"closed","InvalidStateError"]"#);
    assert!(!crate::audio::owed());
    assert_eq!(p.wait("const c = new OfflineAudioContext(32, 1e9, 48000); await c.startRendering()"), r#""NotSupportedError""#);
    // What belongs to a frame ends with it.
    assert_eq!(p.wait("const w = f.contentWindow, c = new w.OfflineAudioContext(1, 10, 8000), r = new w.AudioContext(); log = [c instanceof w.OfflineAudioContext, c.state, r.state]; f.remove(); log.push(c.state, r.state); for (const go of [() => c.startRendering(), () => r.resume(), () => r.suspend(), () => r.close(), () => r.decodeAudioData(new ArrayBuffer(1)), async () => new w.AudioContext()]) log.push(await go().catch((e) => e.name)); return log"),
        format!(r#"[true,"suspended","suspended","closed","closed"{}]"#, r#","InvalidStateError""#.repeat(6)));
}

#[test]
fn a_context_says_how_well_it_plays_and_worklets_have_a_port_for_all() {
    let at = serve(&[("/w.js", "text/javascript", "port.onmessage = (e) => port.postMessage([e.data, sampleRate]); port.postMessage('here')")]);
    let mut p = page(&format!("{at}/"), "");
    crate::audio::acted();
    assert_eq!(p.wait("globalThis.c = new AudioContext({ sampleRate: 8000 }); const s = c.playbackStats; return [s.totalDuration, s.minimumLatency, s.averageLatency, s.underrunEvents]"), "[0,0,0,0]");
    p.until("c.currentTime > 0.05");
    assert_eq!(p.wait("c.onstatechange = () => log.push(c.state); c.onsinkchange = () => log.push(c.sinkId.type); await c.setSinkId({ type: 'none' }); while (log.length < 3) await new Promise((r) => setTimeout(r, 5)); return log"), r#"["suspended","none","running"]"#);
    assert_eq!(p.wait("const t = c.createMediaStreamDestination().stream.getTracks()[0], n = c.createMediaStreamTrackSource(t); return [n.numberOfInputs, n instanceof MediaStreamTrackAudioSourceNode, await (async () => new MediaStreamTrackAudioSourceNode(c, {}))().catch((e) => e.name)]"), r#"[0,true,"TypeError"]"#);
    assert_eq!(p.wait("const d = new AudioContext({ sinkId: 'none such' }); await new Promise((r) => { d.onerror = r; }); return d.state"), r#""suspended""#);
    assert_eq!(p.wait("const s = c.playbackStats, a = s.toJSON(), t = performance.now(); while (performance.now() - t < 20); const same = s.totalDuration === a.totalDuration; s.resetLatency(); return [a.totalDuration > 0.05, same, s.minimumLatency === s.averageLatency && s.maximumLatency === s.averageLatency]"), "[true,true,true]");
    assert_eq!(p.wait("const w = c.audioWorklet, got = []; const two = new Promise((r) => { w.port.onmessage = (e) => { got.push(e.data); if (got.length === 2) r(); }; }); w.port.postMessage('hi'); await w.addModule('none.js').catch(() => 0); await w.addModule('w.js'); await two; await c.close(); return got.sort()"), r#"["here",["hi",8000]]"#);
}
