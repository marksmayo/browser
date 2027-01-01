#!/usr/bin/env python3
"""Does a data channel open between Swish and Chrome, and do messages cross it both ways?

A relay on this machine serves one page to both browsers and passes their offers, answers
and candidates between them; the page opens a channel, sends text and bytes each way, reads
the statistics and closes the channel; then the other side opens one that may lose messages,
uses it and closes the connection. The page tells the relay what it saw. Run four times: with
Swish offering and with Chrome offering, data alone and beside audio in one bundle.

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
let dirty = false, reporting = false;
async function report() {
  dirty = true; if (reporting) return; reporting = true;
  while (dirty) { dirty = false; try { await fetch('/result?me=' + me, { method: 'POST', body: JSON.stringify(seen) }); } catch (e) { dirty = true; await new Promise((r) => setTimeout(r, 200)); } }
  reporting = false;
}
const media = q.get('media') === '1';
const pc = new RTCPeerConnection(media ? { bundlePolicy: 'max-bundle' } : {});
let first = null;
pc.onicecandidate = (e) => { if (e.candidate) seen.candidates.push(e.candidate.candidate.replace(/\d+\.\d+\.\d+\.\d+/, 'address').split(' ').slice(4, 8).join(' ')); tell({ candidate: e.candidate ? e.candidate.toJSON() : null }); };
pc.onconnectionstatechange = () => { seen.states.push(pc.connectionState); report(); };
// The second channel: opened by who answered, and ended by closing the connection under it.
function second(ch, mine) {
  seen.second = [ch.label, ch.ordered, ch.maxRetransmits];
  ch.onopen = () => { if (mine) ch.send('again'); };
  ch.onmessage = (e) => { seen.again = e.data; if (mine) { report(); setTimeout(() => { pc.close(); seen.ended = pc.connectionState; report(); }, 300); } else ch.send('and back'); report(); };
  ch.onerror = (e) => { seen.broken = [e.error.name, e.error.errorDetail, e.error.sctpCauseCode]; report(); };
  ch.onclose = () => { if (!mine) { seen.ended = ch.readyState; report(); } };
}
async function stats() {
  const all = {}; (await pc.getStats()).forEach((s) => { all[s.type] = s; });
  const t = all.transport || {}, d = all['data-channel'] || {}, p = all['candidate-pair'] || {};
  seen.stats = [t.dtlsState, t.dtlsRole, t.bytesSent > 150000, t.bytesReceived > 150000, d.messagesSent >= 4, d.messagesReceived >= 4, p.state, typeof p.currentRoundTripTime];
}
let told = false;
async function finish(ch) {
  if (told || seen.got.length < 3 || !seen.theyAreDone) return;
  told = true; await stats(); report();
  // Who offered closes the channel, when the other has looked too.
  if (!offers) ch.send('looked'); else if (seen.looked) ch.close();
}
function use(ch) {
  first = ch;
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
    if (e.data === 'looked') { seen.looked = true; if (seen.stats) ch.close(); return; }
    if (e.data === 'done') { seen.theyAreDone = true; return finish(ch); }
    if (typeof e.data === 'string') seen.got.push(e.data);
    else { const b = new Uint8Array(e.data); let ok = true; if (b.length === 150000) for (let i = 0; i < b.length; i++) ok = ok && b[i] === ((i * 31) & 255); seen.got.push(b.length === 150000 ? 'large ' + (ok ? 'intact' : 'damaged') : Array.from(b).join()); }
    if (seen.got.length === 3) { ch.send('done'); finish(ch); }
    report();
  };
  ch.onclose = () => { seen.closed = true; report(); if (!offers) second(pc.createDataChannel('second', { ordered: false, maxRetransmits: 2 }), true); };
}
if (offers) { if (media) pc.addTransceiver('audio', { direction: 'recvonly' }); use(pc.createDataChannel('between', { protocol: 'test' })); }
pc.ondatachannel = (e) => { if (first) second(e.channel, false); else use(e.channel); };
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


class Server(http.server.ThreadingHTTPServer):
    request_queue_size = 64

    def handle_error(self, *a):
        pass  # A browser that is stopped leaves its connections as they are.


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
        # On Windows the processes that Chrome started do not end with it.
        if os.name == "nt":
            subprocess.run(["taskkill", "/PID", str(p.pid), "/T", "/F"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        else:
            p.terminate()
        try:
            p.wait(10)
        except subprocess.TimeoutExpired:
            p.kill()


def run(args, port, swish_offers, media):
    with Relay.lock:
        Relay.boxes.clear()
        Relay.results.clear()
    at = lambda me, other, role: f"http://127.0.0.1:{port}/page.html?me={me}&other={other}&role={role}&media={int(media)}"
    profile = tempfile.mkdtemp(prefix="swish-webrtc-chrome-")
    chrome = swish = None
    try:
        flags = ["--headless=new", f"--user-data-dir={profile}", "--no-first-run", "--no-default-browser-check", "--disable-gpu", "--disable-extensions", "--disable-background-networking", "--disable-component-update", "--disable-sync", "--disable-default-apps", "--no-pings"]
        if not args.hide:
            flags.append("--disable-features=WebRtcHideLocalIpsWithMdns")
        chrome = subprocess.Popen([args.chrome, *flags, at("chrome", "swish", "answer" if swish_offers else "offer")], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        swish = subprocess.Popen([args.swish, "--headless", f"--wait={args.seconds + 5}", at("swish", "chrome", "offer" if swish_offers else "answer")], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        end = time.time() + args.seconds
        done = lambda r: r.get("ended")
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
        # Chrome's other processes let go of its files a little later.
        for _ in range(20):
            time.sleep(0.5)
            shutil.rmtree(profile, ignore_errors=True)
            if not os.path.exists(profile):
                break


def main():
    # Swish is never run on the profile of whoever runs this.
    os.environ.setdefault("SWISH_PROFILE", tempfile.mkdtemp(prefix="swish-profile-"))
    here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    exe = ".exe" if os.name == "nt" else ""
    ap = argparse.ArgumentParser()
    ap.add_argument("--swish", default=os.path.join(here, "target", "debug", "swish" + exe))
    ap.add_argument("--chrome", default=r"C:\Program Files\Google\Chrome\Application\chrome.exe" if os.name == "nt" else "google-chrome")
    ap.add_argument("--hide", action="store_true", help="leave Chrome hiding its address behind a name")
    ap.add_argument("--seconds", type=int, default=40)
    args = ap.parse_args()
    server = Server(("127.0.0.1", 0), Relay)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    ok = True
    try:
        for swish_offers, media in ((True, False), (False, False), (True, True), (False, True)):
            results = run(args, server.server_address[1], swish_offers, media)
            print(("Swish offers, Chrome answers" if swish_offers else "Chrome offers, Swish answers") + (", with audio" if media else "") + ":")
            for who in ("swish", "chrome"):
                r = results.get(who, {})
                other = "chrome" if who == "swish" else "swish"
                want = [f"hello from {other} \u00e9\u00e8", "1,2,3,254,255", "large intact"]
                offering = (who == "swish") == swish_offers
                # The one that stays is told that the other broke the connection off, and why.
                rest = {"closed": True, "again": "again" if offering else "and back", "second": ["second", False, 2], "ended": "closed", "broken": ["OperationError", "sctp-failure", 12] if offering else None}
                known = r.get("stats") or []
                good = bool(r.get("open")) and r.get("got") == want and all(r.get(k) == v for k, v in rest.items()) and known[:1] == ["connected"] and known[2:] == [True, True, True, True, "succeeded", "number"]
                ok = ok and good
                print(f"  {who}: {'ok' if good else 'NOT ok'}  states={r.get('states')} channel={r.get('channel')} got={r.get('got')} candidates={r.get('candidates')} stats={r.get('stats')} closed={r.get('closed')} second={r.get('second')} again={r.get('again')} broken={r.get('broken')} ended={r.get('ended')}" + (f" error={r['error']}" if r.get("error") else "") + (f" refused={r['refused']}" if r.get("refused") else ""))
    finally:
        server.shutdown()
    print("data channels between Swish and Chrome: " + ("they work" if ok else "they do NOT work"))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
