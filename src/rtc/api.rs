//! What the page's scripts (`webrtc.js`) ask of this side: to read and write descriptions and
//! candidates, to make certificates, and to say what a peer connection's thread is to be given.
//! Everything goes over as JSON text.

use super::cert::Certificate;
use super::peer::{self, Setup};
use super::sdp::{Candidate, Media, Server, Session};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The certificates made for pages, by number: the newest few hundred.
static CERTS: Mutex<Vec<(u32, Arc<Certificate>)>> = Mutex::new(Vec::new());
static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
const MOST_CERTS: usize = 256;
/// How many servers one peer connection may ask for its address, and how many questions all of
/// them together may send in ten seconds.
pub const MOST_SERVERS: usize = 4;
const MOST_QUESTIONS: u32 = 24;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn certificate(id: u32) -> Option<Arc<Certificate>> {
    lock(&CERTS).iter().find(|c| c.0 == id).map(|c| c.1.clone())
}

/// May another STUN server be asked now?
pub fn may_ask_server() -> bool {
    static ASKED: Mutex<Option<(Instant, u32)>> = Mutex::new(None);
    let mut asked = lock(&ASKED);
    let now = Instant::now();
    let (since, n) = asked.get_or_insert((now, 0));
    if now.duration_since(*since) > Duration::from_secs(10) {
        (*since, *n) = (now, 0);
    }
    *n += 1;
    *n <= MOST_QUESTIONS
}

fn candidate(c: &Candidate) -> Value {
    json!({ "foundation": c.foundation, "component": if c.component == 1 { "rtp" } else { "rtcp" }, "protocol": c.protocol, "priority": c.priority, "address": c.address, "port": c.port, "type": c.kind,
        "tcpType": c.tcp_type, "relatedAddress": c.related.as_ref().map(|r| r.0.clone()), "relatedPort": c.related.as_ref().map(|r| r.1), "usernameFragment": c.get("ufrag") })
}

fn medium(s: &Session, m: &Media) -> Value {
    let prints: Vec<Value> = s.fingerprints(m).iter().map(|(hash, bytes)| json!([hash, super::cert::show(bytes)])).collect();
    // A medium that is offered only in the bundle says port 0, and is not turned down for it (RFC 9143).
    let port = if m.port == 0 && m.attr("bundle-only").is_some() { 9 } else { m.port };
    // What the first format is, for a medium that is taken up with nothing sent in it.
    let map = m.attrs("rtpmap").find(|r| r.split(' ').next() == m.fmts.first().map(|f| f.as_str()));
    json!({ "kind": m.kind, "port": port, "map": map, "mux": m.attr("rtcp-mux").is_some(), "proto": m.proto, "fmts": m.fmts, "mid": m.attr("mid"), "direction": m.direction(), "ufrag": s.of(m, "ice-ufrag"), "pwd": s.of(m, "ice-pwd"),
        "setup": s.of(m, "setup"), "fingerprints": prints, "sctpPort": m.attr("sctp-port").and_then(|p| p.parse::<u16>().ok()), "maxMessageSize": m.attr("max-message-size").and_then(|p| p.parse::<u64>().ok()),
        "candidates": m.attrs("candidate").map(|c| format!("candidate:{c}")).collect::<Vec<_>>(), "ended": m.attr("end-of-candidates").is_some(),
        "trickle": s.of(m, "ice-options").is_some_and(|o| o.split(' ').any(|o| o == "trickle")) })
}

/// Write the description a peer connection makes: an offer, or an answer.
fn write(spec: &Value) -> String {
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let mut s = Session::default();
    let line = |k: char, v: String| (k, v);
    s.lines.push(line('v', "0".into()));
    s.lines.push(line('o', format!("- {} {} IN IP4 127.0.0.1", text(spec, "id"), spec["version"].as_u64().unwrap_or(1))));
    s.lines.push(line('s', "-".into()));
    s.lines.push(line('t', "0 0".into()));
    let media = spec["media"].as_array().cloned().unwrap_or_default();
    let together: Vec<String> = media.iter().filter(|m| m["accepted"] == true).map(|m| text(m, "mid")).collect();
    if !together.is_empty() {
        s.lines.push(line('a', format!("group:BUNDLE {}", together.join(" "))));
    }
    s.lines.push(line('a', "msid-semantic: WMS".into()));
    let mut first = true;
    for m in &media {
        let accepted = m["accepted"] == true;
        let fmts: Vec<String> = m["fmts"].as_array().map(|f| f.iter().filter_map(|f| f.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let mut out = Media { kind: text(m, "kind"), port: if accepted { 9 } else { 0 }, ports: None, proto: text(m, "proto"), fmts, lines: vec![('c', "IN IP4 0.0.0.0".into())] };
        if accepted {
            // All share one way, whose candidates are told with the first of them.
            if std::mem::take(&mut first) {
                for c in m["candidates"].as_array().into_iter().flatten().filter_map(|c| c.as_str()) {
                    out.lines.push(('a', c.to_string()));
                }
                if m["ended"] == true {
                    out.put("end-of-candidates", "");
                }
            }
            out.put("ice-ufrag", &text(spec, "ufrag"));
            out.put("ice-pwd", &text(spec, "pwd"));
            out.put("ice-options", "trickle");
            out.put("fingerprint", &format!("sha-256 {}", text(spec, "fingerprint")));
            out.put("setup", &text(m, "setup"));
            out.put("mid", &text(m, "mid"));
            if m["kind"] == "application" {
                out.put("sctp-port", &peer::SCTP_PORT.to_string());
                out.put("max-message-size", &peer::MAX_MESSAGE.to_string());
            } else {
                // Taken up for the sake of the way it shares, with nothing sent in it either way.
                out.put("inactive", "");
                out.put("rtcp-mux", "");
                if let Some(map) = m["map"].as_str() {
                    out.put("rtpmap", map);
                }
            }
        } else {
            if m["mid"].is_string() {
                out.put("mid", &text(m, "mid"));
            }
            out.put("inactive", "");
        }
        s.media.push(out);
    }
    s.write()
}

/// Answer a question from the page's scripts. What comes back is JSON.
pub fn call(op: &str, a: &str, b: &str, c: &str) -> String {
    let out = match op {
        "server" => Server::read(a).map_or(Value::Null, |s| json!({ "turn": s.turn, "secure": s.secure, "host": s.host, "port": s.port, "tcp": s.tcp })),
        "candidate" => Candidate::read(a).map_or(Value::Null, |c| candidate(&c)),
        "certificate" => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            match Certificate::generate(now, 30) {
                Some(cert) => {
                    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let out = json!({ "id": id, "expires": cert.expires, "fingerprint": cert.fingerprint(), "der": base64(&cert.der) });
                    let mut certs = lock(&CERTS);
                    if certs.len() >= MOST_CERTS {
                        certs.remove(0);
                    }
                    certs.push((id, Arc::new(cert)));
                    out
                }
                None => Value::Null,
            }
        }
        "read" => match Session::read(a) {
            Ok(s) => json!({ "bundles": s.bundles(), "media": s.media.iter().map(|m| medium(&s, m)).collect::<Vec<_>>(), "sdp": s.write() }),
            Err(e) => {
                let line = e.strip_prefix("line ").and_then(|l| l.split(':').next()).and_then(|n| n.parse::<u32>().ok());
                json!({ "error": e, "line": line })
            }
        },
        "write" => serde_json::from_str::<Value>(a).map_or(Value::Null, |spec| Value::from(write(&spec))),
        // Add a line (a candidate, or that there are no more) to a medium of a description.
        "add" => match (Session::read(a), b.parse::<usize>()) {
            (Ok(mut s), Ok(i)) if i < s.media.len() && (c == "end-of-candidates" || Candidate::read(c).is_some()) => {
                if !s.media[i].lines.iter().any(|l| l.0 == 'a' && l.1 == c) {
                    s.media[i].lines.push(('a', c.to_string()));
                }
                Value::from(s.write())
            }
            _ => Value::Null,
        },
        _ => Value::Null,
    };
    out.to_string()
}

pub fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// What a peer connection's thread is to start with, as the page's scripts ask for it:
/// `{ufrag, pwd, cert, controlling, relay, servers: [[host, port], ..]}`. `secure` says the page
/// is one that may be given (the name of) this machine's address; `udp` that datagrams may be
/// sent at all. Answers the setup, whether to open a socket, and the STUN servers to ask.
pub fn setup(spec: &str, secure: bool, udp: bool) -> Option<(Setup, bool, Vec<(String, u16)>)> {
    let v = serde_json::from_str::<Value>(spec).ok()?;
    let text = |k: &str| v[k].as_str().map(str::to_string);
    let cert = certificate(v["cert"].as_u64()? as u32)?;
    let (ufrag, pwd) = (text("ufrag")?, text("pwd")?);
    // Only relayed candidates are wanted, and there is nobody to relay: nothing goes out.
    let udp = udp && v["relay"] != true;
    let mut servers = Vec::new();
    for s in v["servers"].as_array().into_iter().flatten() {
        if let (Some(host), Some(port)) = (s[0].as_str(), s[1].as_u64()) {
            let fine = port >= 1024 && port <= 65535 || port == 443;
            if udp && fine && servers.len() < MOST_SERVERS && may_ask_server() {
                servers.push((host.to_string(), port as u16));
            }
        }
    }
    Some((Setup { ufrag, pwd, cert, controlling: v["controlling"] == true, hosts: secure, servers: 0 }, udp, servers))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(op: &str, a: &str, b: &str, c: &str) -> Value {
        serde_json::from_str(&call(op, a, b, c)).unwrap()
    }

    #[test]
    fn a_description_is_written_and_read_back() {
        let cert = ask("certificate", "", "", "");
        assert!(cert["id"].as_u64().unwrap() > 0 && cert["fingerprint"].as_str().unwrap().len() == 95);
        let spec = json!({ "id": "4611731400430051336", "version": 2, "ufrag": "abcd", "pwd": "aaaaaaaaaaaaaaaaaaaaaaaa", "fingerprint": cert["fingerprint"], "media": [
            { "kind": "audio", "mid": "0", "accepted": false, "proto": "UDP/TLS/RTP/SAVPF", "fmts": ["0"] },
            { "kind": "application", "mid": "1", "accepted": true, "proto": "UDP/DTLS/SCTP", "fmts": ["webrtc-datachannel"], "setup": "actpass", "candidates": ["candidate:1 1 udp 2130706431 x.local 5000 typ host"], "ended": true },
        ] });
        let sdp = ask("write", &spec.to_string(), "", "");
        let sdp = sdp.as_str().unwrap();
        assert!(sdp.starts_with("v=0\r\no=- 4611731400430051336 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\na=group:BUNDLE 1\r\na=msid-semantic: WMS\r\nm=audio 0 UDP/TLS/RTP/SAVPF 0\r\nc=IN IP4 0.0.0.0\r\na=mid:0\r\na=inactive\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\nc=IN IP4 0.0.0.0\r\na=candidate:1 1 udp 2130706431 x.local 5000 typ host\r\na=end-of-candidates\r\na=ice-ufrag:abcd\r\n"), "{sdp}");
        let read = ask("read", sdp, "", "");
        assert_eq!(read["sdp"], sdp);
        assert_eq!(read["bundles"], json!([["1"]]));
        let (audio, data) = (&read["media"][0], &read["media"][1]);
        assert_eq!((audio["kind"].as_str(), audio["port"].as_u64(), audio["mid"].as_str(), audio["direction"].as_str()), (Some("audio"), Some(0), Some("0"), Some("inactive")));
        assert_eq!((data["ufrag"].as_str(), data["setup"].as_str(), data["sctpPort"].as_u64(), data["maxMessageSize"].as_u64(), data["trickle"].as_bool(), data["ended"].as_bool()), (Some("abcd"), Some("actpass"), Some(5000), Some(262144), Some(true), Some(true)));
        assert_eq!(data["fingerprints"], json!([["sha-256", cert["fingerprint"]]]));
        assert_eq!(data["candidates"], json!(["candidate:1 1 udp 2130706431 x.local 5000 typ host"]));
        // A candidate is added to the medium it is for, once; what is no candidate is not.
        let more = ask("add", sdp, "1", "candidate:2 1 udp 1 10.0.0.1 9 typ host");
        assert!(more.as_str().unwrap().ends_with("a=max-message-size:262144\r\na=candidate:2 1 udp 1 10.0.0.1 9 typ host\r\n"));
        assert_eq!(ask("add", more.as_str().unwrap(), "1", "candidate:2 1 udp 1 10.0.0.1 9 typ host"), more);
        assert_eq!(ask("add", sdp, "2", "candidate:2 1 udp 1 10.0.0.1 9 typ host"), Value::Null);
        assert_eq!(ask("add", sdp, "1", "candidate:2 1 udp"), Value::Null);
        assert_eq!(ask("add", sdp, "1", "x\r\nm=audio 9 RTP 0"), Value::Null);
        // What cannot be read says where.
        let bad = ask("read", "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\na=setup:sideways\r\n", "", "");
        assert_eq!(bad["line"], 5);
        assert_eq!(ask("candidate", "candidate:1 2 udp 5 1.2.3.4 9 typ srflx raddr 0.0.0.0 rport 0 ufrag xy", "", ""), json!({ "foundation": "1", "component": "rtcp", "protocol": "udp", "priority": 5, "address": "1.2.3.4", "port": 9, "type": "srflx", "tcpType": null, "relatedAddress": "0.0.0.0", "relatedPort": 0, "usernameFragment": "xy" }));
        assert_eq!(ask("server", "turn:example.org?transport=tcp", "", "")["tcp"], true);
        assert_eq!(ask("server", "http://example.org", "", ""), Value::Null);
        assert_eq!(ask("nothing", "", "", ""), Value::Null);
        // What a thread is given: no socket when only relays are wanted, or when datagrams may not go out.
        let open = |relay: bool| json!({ "ufrag": "abcd", "pwd": "aaaaaaaaaaaaaaaaaaaaaaaa", "cert": cert["id"], "controlling": true, "relay": relay, "servers": [["stun.example.org", 3479], ["stun.example.org", 22], ["a", 3478], ["b", 3478], ["c", 3478], ["d", 3478]] }).to_string();
        let (s, udp, servers) = setup(&open(false), true, true).unwrap();
        assert!(s.controlling && s.hosts && udp && servers.len() == MOST_SERVERS && servers[0] == ("stun.example.org".to_string(), 3479) && servers[1].0 == "a");
        let (_, udp, servers) = setup(&open(true), true, true).unwrap();
        assert!(!udp && servers.is_empty());
        let (s, udp, servers) = setup(&open(false), false, false).unwrap();
        assert!(!udp && servers.is_empty() && !s.hosts);
        assert!(setup("{}", true, true).is_none());
        assert!(setup(&open(false).replace(&format!("\"cert\":{}", cert["id"]), "\"cert\":0"), true, true).is_none());
        assert_eq!(base64(b"any carnal pleas"), "YW55IGNhcm5hbCBwbGVhcw==");
    }
}
