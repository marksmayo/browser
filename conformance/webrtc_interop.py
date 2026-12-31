#!/usr/bin/env python3
"""Does a data channel open between Swish and Chrome, and do messages cross it both ways?

A relay on this machine serves one page to both browsers and passes their offers, answers
and candidates between them; the page opens a channel, sends text and bytes each way, and
tells the relay what it saw. Run twice: with Swish offering, and with Chrome offering.

    python conformance/webrtc_interop.py [--swish PATH] [--chrome PATH] [--hide] [--seconds N]

Chrome is started with its own empty profile in a temporary folder, and told to give its
real address in candidates (--disable-features=WebRtcHideLocalIpsWithMdns): by default both
browsers hide theirs behind names that only they can resolve, and two that hide find no
way to each other on one network without a STUN server. --hide leaves Chrome as it is, to
see that. Everything started here is stopped again.
"""
import argparse, http.server, json, os, shutil, subprocess, sys, tempfile, threading, time
from urllib.parse import urlparse, parse_qs

PAGE = r"""<!DOCTYPE html><meta charset=utf-8><title>WebRTC between browsers</title><script>
const q = new URLSearchParams(location.search), me = q.get('me'), other = q.get('other'), offers = q.get('role') === 'offer';
const seen = { me, role: q.get('role'), states: [], got: [], candidates: [] };
const tell = (what) => fetch('/send?to=' + other, { method: 'POST', body: JSON.stringify(what) });
const report = () => fetch('/result?me=' + me, { method: 'POST', body: JSON.stringify(seen) });
const pc = new RTCPeerConnection();
pc.onicecandidate = (e) => { if (e.candidate) seen.candidates.push(e.candidate.candidate.replace(/\d+\.\d+\.\d+\.\d+/, 'address').split(' ').slice(4, 8).join(' ')); tell({ candidate: e.candidate ? e.candidate.toJSON() : null }); };
pc.onconnectionstatechange = () => { seen.states.push(pc.connectionState); report(); };
function use(ch) {
  seen.channel = [ch.label, ch.protocol, ch.ordered, ch.id];
  ch.binaryType = 'arraybuffer';
  ch.onopen = () => {
    seen.open = true;
    ch.send('hello from ' + me + ' \u00e9\u00e8');
    ch.send(new Uint8Array([1, 2, 3, 254, 255]));
    const big = new Uint8Array(150000); for (let i = 0; i < big.length; i++) big[i] = i * 31; ch.send(big);
    report();
  };
  ch.onmessage = (e) => {
    if (typeof e.data === 'string') seen.got.push(e.data);
    else { const b = new Uint8Array(e.data); let ok = true; if (b.length === 150000) for (let i = 0; i < b.length; i++) ok = ok && b[i] === ((i * 31) & 255); seen.got.push(b.length === 150000 ? 'large ' + (ok ? 'intact' : 'damaged') : Array.from(b).join()); }
    report();
  };
  ch.onclose = () => { seen.closed = true; report(); };
}
if (offers) use(pc.createDataChannel('between', { protocol: 'test' })); else pc.ondatachannel = (e) => use(e.channel);
let waiting = [];
async function hear(m) {
  if (m.sdp) {
    await pc.setRemoteDescription(m.sdp);
    if (m.sdp.type === 'offer') { await pc.setLocalDescription(await pc.createAnswer()); tell({ sdp: { type: pc.localDescription.type, sdp: pc.localDescription.sdp } }); }
    for (const c of waiting.splice(0)) await pc.addIceCandidate(c).catch((e) => seen.refused = String(e));
  } else if ('candidate' in m) {
    if (!pc.remoteDescription) waiting.push(m.candidate); else await pc.addIceCandidate(m.candidate).catch((e) => seen.refused = String(e));
  }
}
let busy = false;
setInterval(async () => {
  if (busy) return; busy = true;
  try { for (const m of await (await fetch('/recv?me=' + me)).json()) await hear(m); } catch (e) { seen.error = String(e); report(); }
  busy = false;
}, 150);
(async () => { if (offers) { await pc.setLocalDescription(await pc.createOffer()); tell({ sdp: { type: 'offer', sdp: pc.localDescription.sdp } }); } })().catch((e) => { seen.error = String(e); report(); });
</script>"""


class Relay(http.server.BaseHTTPRequestHandler):
    boxes, results, lock = {}, {}, threading.Lock()

    def log_message(self, *a):
        pass

    def answer(self, body, kind="application/json"):
        body = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        u = urlparse(self.path)
        if u.path == "/page.html":
            return self.answer(PAGE, "text/html; charset=utf-8")
        if u.path == "/recv":
            me = parse_qs(u.query).get("me", [""])[0]
            with Relay.lock:
                out, Relay.boxes[me] = Relay.boxes.get(me, []), []
            return self.answer(json.dumps(out))
        self.send_error(404)

    def do_POST(self):
        u = urlparse(self.path)
        q = parse_qs(u.query)
        body = self.rfile.read(min(int(self.headers.get("Content-Length") or 0), 1 << 20)).decode("utf-8", "replace")
        try:
            what = json.loads(body)
        except ValueError:
            return self.send_error(400)
        with Relay.lock:
            if u.path == "/send":
                Relay.boxes.setdefault(q.get("to", [""])[0], []).append(what)
            elif u.path == "/result":
                Relay.results[q.get("me", [""])[0]] = what
        self.answer("{}")


def stop(p):
    if p and p.poll() is None:
        p.terminate()
        try:
            p.wait(10)
        except subprocess.TimeoutExpired:
            p.kill()


def run(args, port, swish_offers):
    with Relay.lock:
        Relay.boxes.clear()
        Relay.results.clear()
    at = lambda me, other, role: f"http://127.0.0.1:{port}/page.html?me={me}&other={other}&role={role}"
    profile = tempfile.mkdtemp(prefix="swish-webrtc-chrome-")
    chrome = swish = None
    try:
        flags = ["--headless=new", f"--user-data-dir={profile}", "--no-first-run", "--no-default-browser-check", "--disable-gpu", "--disable-extensions"]
        if not args.hide:
            flags.append("--disable-features=WebRtcHideLocalIpsWithMdns")
        chrome = subprocess.Popen([args.chrome, *flags, at("chrome", "swish", "answer" if swish_offers else "offer")], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        swish = subprocess.Popen([args.swish, "--headless", f"--wait={args.seconds + 5}", at("swish", "chrome", "offer" if swish_offers else "answer")], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        end = time.time() + args.seconds
        done = lambda r: r.get("open") and len(r.get("got", [])) >= 3
        while time.time() < end:
            with Relay.lock:
                if all(done(Relay.results.get(k, {})) for k in ("swish", "chrome")):
                    break
            time.sleep(0.2)
        with Relay.lock:
            return json.loads(json.dumps(Relay.results))
    finally:
        stop(swish)
        stop(chrome)
        time.sleep(0.5)
        shutil.rmtree(profile, ignore_errors=True)


def main():
    here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    exe = ".exe" if os.name == "nt" else ""
    ap = argparse.ArgumentParser()
    ap.add_argument("--swish", default=os.path.join(here, "target", "debug", "swish" + exe))
    ap.add_argument("--chrome", default=r"C:\Program Files\Google\Chrome\Application\chrome.exe" if os.name == "nt" else "google-chrome")
    ap.add_argument("--hide", action="store_true", help="leave Chrome hiding its address behind a name")
    ap.add_argument("--seconds", type=int, default=40)
    args = ap.parse_args()
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Relay)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    ok = True
    try:
        for swish_offers in (True, False):
            results = run(args, server.server_address[1], swish_offers)
            print(("Swish offers, Chrome answers" if swish_offers else "Chrome offers, Swish answers") + ":")
            for who in ("swish", "chrome"):
                r = results.get(who, {})
                other = "chrome" if who == "swish" else "swish"
                want = [f"hello from {other} \u00e9\u00e8", "1,2,3,254,255", "large intact"]
                good = bool(r.get("open")) and sorted(r.get("got", [])) == sorted(want)
                ok = ok and good
                print(f"  {who}: {'ok' if good else 'NOT ok'}  states={r.get('states')} channel={r.get('channel')} got={r.get('got')} candidates={r.get('candidates')}" + (f" error={r['error']}" if r.get("error") else "") + (f" refused={r['refused']}" if r.get("refused") else ""))
    finally:
        server.shutdown()
    print("data channels between Swish and Chrome: " + ("they work" if ok else "they do NOT work"))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
