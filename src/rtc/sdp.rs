//! Session descriptions (SDP, RFC 8866) as peer connections exchange them (JSEP, RFC 9429), and the
//! candidates in them (RFC 8839).
//!
//! A description is read into its lines, kept in order, so that what is written back is what was
//! read; what a peer connection needs is looked up in them. Descriptions come from the page, which
//! got them from anybody: whatever does not follow the grammar is refused, with the line it is on.

/// A session description: the lines before the first medium, then each medium with its lines.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Session {
    pub lines: Vec<(char, String)>,
    pub media: Vec<Media>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Media {
    pub kind: String,
    pub port: u16,
    /// How many ports, where the line says (`9/2`).
    pub ports: Option<u16>,
    pub proto: String,
    pub fmts: Vec<String>,
    pub lines: Vec<(char, String)>,
}

/// The longest description read, and the most media in one.
pub const LARGEST: usize = 512 * 1024;
const MOST_MEDIA: usize = 256;

fn token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`{|}~".contains(&b))
}

fn ice_chars(s: &str, least: usize) -> bool {
    (least..=256).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

fn digits(s: &str, most: usize) -> bool {
    !s.is_empty() && s.len() <= most && s.bytes().all(|b| b.is_ascii_digit())
}

/// The value of an attribute among lines: `Some("")` for one that is only a name.
fn attr<'a>(lines: &'a [(char, String)], name: &str) -> Option<&'a str> {
    attrs(lines, name).next()
}

fn attrs<'a, 'n>(lines: &'a [(char, String)], name: &'n str) -> impl Iterator<Item = &'a str> + use<'a, 'n> {
    lines.iter().filter(|l| l.0 == 'a').filter_map(move |l| match l.1.split_once(':') {
        Some((n, v)) if n == name => Some(v),
        None if l.1 == name => Some(""),
        _ => None,
    })
}

/// Is an attribute what it has to be, as far as a peer connection relies on it?
fn check(value: &str) -> Result<(), String> {
    let (name, v) = value.split_once(':').unwrap_or((value, ""));
    let ok = match name {
        _ if !token(name) => false,
        "candidate" => Candidate::read(value).is_some(),
        "fingerprint" => v.split_once(' ').is_some_and(|(hash, print)| token(hash) && fingerprint(print).is_some()),
        "setup" => matches!(v, "active" | "passive" | "actpass" | "holdconn"),
        "ice-ufrag" => ice_chars(v, 4),
        "ice-pwd" => ice_chars(v, 22),
        "mid" => token(v),
        "sctp-port" => digits(v, 5) && v.parse::<u16>().is_ok(),
        "max-message-size" => digits(v, 18),
        "group" => v.split(' ').all(token),
        _ => true,
    };
    if ok { Ok(()) } else { Err(format!("a={value} is not a valid attribute")) }
}

/// The bytes of a fingerprint written as `AB:CD:...`.
pub fn fingerprint(text: &str) -> Option<Vec<u8>> {
    let bytes: Option<Vec<u8>> = text.split(':').map(|p| if p.len() == 2 { u8::from_str_radix(p, 16).ok() } else { None }).collect();
    bytes.filter(|b| (16..=64).contains(&b.len()))
}

impl Session {
    pub fn read(text: &str) -> Result<Session, String> {
        if text.len() > LARGEST {
            return Err("the description is too long".into());
        }
        let mut s = Session::default();
        let mut seen = String::new();
        for (n, raw) in text.split('\n').enumerate() {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            let bad = |why: &str| format!("line {}: {why}", n + 1);
            if line.is_empty() {
                // Only after the last line.
                if text.split('\n').skip(n + 1).any(|l| !l.trim_end_matches('\r').is_empty()) {
                    return Err(bad("an empty line"));
                }
                break;
            }
            let mut chars = line.chars();
            let (Some(kind), Some('=')) = (chars.next(), chars.next()) else { return Err(bad("not of the form x=value")) };
            let value = chars.as_str();
            if value.contains('\0') || value.contains('\r') {
                return Err(bad("a character that may not be there"));
            }
            if kind == 'm' {
                let parts: Vec<&str> = value.split(' ').collect();
                let [media, port, proto, fmts @ ..] = &parts[..] else { return Err(bad("m= needs a medium, a port, a protocol and a format")) };
                let (port, ports) = port.split_once('/').map_or((*port, None), |(p, n)| (p, Some(n)));
                let ports = match ports {
                    Some(n) if digits(n, 5) => Some(n.parse::<u16>().map_err(|_| bad("too many ports"))?),
                    Some(_) => return Err(bad("the number of ports is not a number")),
                    None => None,
                };
                if !token(media) || !digits(port, 5) || port.parse::<u16>().is_err() || fmts.is_empty() || !proto.split('/').all(token) || !fmts.iter().all(|f| token(f)) {
                    return Err(bad("m= is not a medium, a port, a protocol and formats"));
                }
                if s.media.len() >= MOST_MEDIA {
                    return Err(bad("too many media"));
                }
                s.media.push(Media { kind: media.to_string(), port: port.parse().unwrap_or(0), ports, proto: proto.to_string(), fmts: fmts.iter().map(|f| f.to_string()).collect(), lines: Vec::new() });
                continue;
            }
            let in_media = !s.media.is_empty();
            // What may stand where (RFC 8866, section 5): the first three lines are fixed, a
            // session has a time, and a medium has only some kinds of lines.
            let fits = match (seen.len(), kind) {
                (0, 'v') => value == "0",
                (1, 'o') => {
                    let f: Vec<&str> = value.split(' ').collect();
                    f.len() == 6 && !f[0].is_empty() && digits(f[1], 20) && digits(f[2], 20) && token(f[3]) && token(f[4]) && !f[5].is_empty()
                }
                (2, 's') => true,
                (0..=2, _) => false,
                (_, 'i' | 'c' | 'b' | 'k') => true,
                (_, 'u' | 'e' | 'p' | 't' | 'r' | 'z') => !in_media,
                (_, 'a') => {
                    check(value).map_err(|e| bad(&e))?;
                    true
                }
                _ => false,
            };
            if !fits {
                return Err(bad(match seen.len() {
                    0 => "a description starts with v=0",
                    1 => "o= is missing or is not six fields",
                    2 => "s= is missing",
                    _ => "a line that may not be there",
                }));
            }
            if !in_media && seen.len() < 4096 {
                seen.push(kind);
            }
            match s.media.last_mut() {
                Some(m) => m.lines.push((kind, value.to_string())),
                None => s.lines.push((kind, value.to_string())),
            }
        }
        if !seen.starts_with("vos") || !seen.contains('t') {
            return Err("the description lacks its first lines (v=, o=, s=, t=)".into());
        }
        Ok(s)
    }

    pub fn write(&self) -> String {
        let mut out = String::new();
        let mut line = |k: char, v: &str| {
            out.push(k);
            out.push('=');
            out.push_str(v);
            out.push_str("\r\n");
        };
        self.lines.iter().for_each(|l| line(l.0, &l.1));
        for m in &self.media {
            let port = m.ports.map_or(m.port.to_string(), |n| format!("{}/{n}", m.port));
            line('m', &format!("{} {port} {} {}", m.kind, m.proto, m.fmts.join(" ")));
            m.lines.iter().for_each(|l| line(l.0, &l.1));
        }
        out
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        attr(&self.lines, name)
    }

    /// The groups of media that share a transport: each the mids in it.
    pub fn bundles(&self) -> Vec<Vec<&str>> {
        attrs(&self.lines, "group").filter_map(|g| g.strip_prefix("BUNDLE")).map(|g| g.split(' ').filter(|m| !m.is_empty()).collect()).collect()
    }

    /// An attribute of a medium, or the session's where the medium has none of its own.
    pub fn of<'a>(&'a self, m: &'a Media, name: &str) -> Option<&'a str> {
        m.attr(name).or_else(|| self.attr(name))
    }

    /// The fingerprints that hold for a medium: by hash, as bytes.
    pub fn fingerprints(&self, m: &Media) -> Vec<(String, Vec<u8>)> {
        let own: Vec<&str> = attrs(&m.lines, "fingerprint").collect();
        let all = if own.is_empty() { attrs(&self.lines, "fingerprint").collect() } else { own };
        all.iter().filter_map(|f| f.split_once(' ')).filter_map(|(hash, print)| Some((hash.to_ascii_lowercase(), fingerprint(print)?))).collect()
    }
}

impl Media {
    pub fn attr(&self, name: &str) -> Option<&str> {
        attr(&self.lines, name)
    }

    pub fn attrs<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        attrs(&self.lines, name)
    }

    pub fn direction(&self) -> &'static str {
        ["sendonly", "recvonly", "inactive"].into_iter().find(|d| self.attr(d).is_some()).unwrap_or("sendrecv")
    }

    pub fn put(&mut self, name: &str, value: &str) {
        self.lines.push(('a', if value.is_empty() { name.to_string() } else { format!("{name}:{value}") }));
    }
}

/// A candidate: one address at which a peer might be reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub foundation: String,
    pub component: u16,
    /// `udp` or `tcp`.
    pub protocol: String,
    pub priority: u32,
    /// An address, or a name to be looked up.
    pub address: String,
    pub port: u16,
    /// `host`, `srflx`, `prflx` or `relay`.
    pub kind: String,
    pub tcp_type: Option<String>,
    pub related: Option<(String, u16)>,
    /// The rest: pairs of a name and a value.
    pub more: Vec<(String, String)>,
}

impl Candidate {
    /// Read `candidate:...` (with or without `a=` is not for here: the line's value alone).
    pub fn read(text: &str) -> Option<Candidate> {
        let rest = text.strip_prefix("candidate:")?;
        if rest.len() > 1024 {
            return None;
        }
        let mut parts = rest.split(' ');
        let foundation = parts.next().filter(|f| f.len() <= 32 && ice_chars(f, 1))?;
        let component = parts.next().filter(|c| digits(c, 3)).and_then(|c| c.parse::<u16>().ok()).filter(|c| (1..=256).contains(c))?;
        let protocol = parts.next().map(str::to_ascii_lowercase).filter(|p| p == "udp" || p == "tcp")?;
        let priority = parts.next().filter(|p| digits(p, 10)).and_then(|p| p.parse::<u32>().ok()).filter(|p| (1..=0x7fff_ffff).contains(p))?;
        let address = parts.next().filter(|a| !a.is_empty() && a.len() <= 255 && a.bytes().all(|b| b.is_ascii_alphanumeric() || b".:-_%".contains(&b)))?;
        let port = parts.next().filter(|p| digits(p, 5)).and_then(|p| p.parse::<u16>().ok())?;
        if parts.next()? != "typ" {
            return None;
        }
        let kind = parts.next().map(str::to_ascii_lowercase).filter(|k| matches!(k.as_str(), "host" | "srflx" | "prflx" | "relay"))?;
        let mut more: Vec<&str> = parts.collect();
        if more.iter().any(|m| m.is_empty()) || more.len() % 2 != 0 {
            return None;
        }
        let mut related = None;
        if more.first() == Some(&"raddr") {
            if more.get(2) != Some(&"rport") {
                return None;
            }
            related = Some((more[1].to_string(), more.get(3).filter(|p| digits(p, 5)).and_then(|p| p.parse::<u16>().ok())?));
            more.drain(..4);
        }
        if related.is_none() && kind != "host" {
            return None;
        }
        let mut tcp_type = None;
        if more.first() == Some(&"tcptype") {
            tcp_type = Some(more[1].to_ascii_lowercase()).filter(|t| matches!(t.as_str(), "active" | "passive" | "so"));
            tcp_type.as_ref()?;
            more.drain(..2);
        }
        if (protocol == "tcp" && tcp_type.is_none() && kind != "relay") || more.iter().step_by(2).any(|n| *n == "tcptype") {
            return None;
        }
        if protocol != "tcp" {
            tcp_type = None;
        }
        let more = more.chunks(2).map(|p| (p[0].to_string(), p[1].to_string())).collect();
        Some(Candidate { foundation: foundation.to_string(), component, protocol, priority, address: address.to_string(), port, kind, tcp_type, related, more })
    }

    pub fn write(&self) -> String {
        let mut out = format!("candidate:{} {} {} {} {} {} typ {}", self.foundation, self.component, self.protocol, self.priority, self.address, self.port, self.kind);
        if let Some((addr, port)) = &self.related {
            out += &format!(" raddr {addr} rport {port}");
        }
        if let Some(t) = &self.tcp_type {
            out += &format!(" tcptype {t}");
        }
        self.more.iter().for_each(|(n, v)| out += &format!(" {n} {v}"));
        out
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.more.iter().find(|m| m.0 == name).map(|m| m.1.as_str())
    }
}

/// Where a STUN or TURN server is, from its address as a page gives it (RFC 7064, RFC 7065).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub turn: bool,
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub tcp: bool,
}

impl Server {
    pub fn read(url: &str) -> Option<Server> {
        let (scheme, rest) = url.split_once(':')?;
        let (turn, secure) = match scheme.to_ascii_lowercase().as_str() {
            "stun" => (false, false),
            "stuns" => (false, true),
            "turn" => (true, false),
            "turns" => (true, true),
            _ => return None,
        };
        let (place, query) = rest.split_once('?').map_or((rest, None), |(p, q)| (p, Some(q)));
        let tcp = match query {
            None => secure,
            Some("transport=udp") if turn => false,
            Some("transport=tcp") if turn => true,
            Some(_) => return None,
        };
        // A name, an IPv4 address, or an IPv6 address in brackets; then perhaps a port.
        let (host, port) = if let Some(v6) = place.strip_prefix('[') {
            let (addr, after) = v6.split_once(']')?;
            addr.parse::<std::net::Ipv6Addr>().ok()?;
            (addr, after.strip_prefix(':').or(Some(after).filter(|a| a.is_empty()))?)
        } else {
            place.split_once(':').unwrap_or((place, ""))
        };
        let named = !host.is_empty() && host.len() <= 253 && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b':');
        if !named || (host.contains(':') && !place.starts_with('[')) {
            return None;
        }
        let port = match port {
            "" if place.ends_with(':') => return None,
            "" => if secure { 5349 } else { 3478 },
            p if digits(p, 5) => p.parse::<u16>().ok().filter(|p| *p != 0)?,
            _ => return None,
        };
        Some(Server { turn, secure, host: host.to_string(), port, tcp })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME: &str = "v=0\r\no=- 4611731400430051336 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\na=group:BUNDLE 0 1\r\na=extmap-allow-mixed\r\na=msid-semantic: WMS\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111 63\r\nc=IN IP4 0.0.0.0\r\na=rtcp:9 IN IP4 0.0.0.0\r\na=ice-ufrag:Nq3P\r\na=ice-pwd:mW0nQk8bX1yZ4rT7uVwYzAbC\r\na=ice-options:trickle\r\na=fingerprint:sha-256 7B:8B:F0:65:5F:78:E2:51:3B:AC:6F:F3:3F:46:1B:35:DC:B8:5F:64:1A:24:C2:43:F0:A1:58:D0:A1:2C:19:08\r\na=setup:actpass\r\na=mid:0\r\na=recvonly\r\na=rtcp-mux\r\na=rtpmap:111 opus/48000/2\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\nc=IN IP4 0.0.0.0\r\na=ice-ufrag:Nq3P\r\na=ice-pwd:mW0nQk8bX1yZ4rT7uVwYzAbC\r\na=fingerprint:sha-256 7B:8B:F0:65:5F:78:E2:51:3B:AC:6F:F3:3F:46:1B:35:DC:B8:5F:64:1A:24:C2:43:F0:A1:58:D0:A1:2C:19:08\r\na=setup:actpass\r\na=mid:1\r\na=sctp-port:5000\r\na=max-message-size:262144\r\na=candidate:1905690388 1 udp 2113937151 192.168.0.1 58041 typ host generation 0 ufrag Nq3P network-cost 50\r\na=end-of-candidates\r\n";

    #[test]
    fn a_description_is_read_and_written_back_the_same() {
        let s = Session::read(CHROME).unwrap();
        assert_eq!(s.write(), CHROME);
        // Without the carriage returns it is the same description.
        assert_eq!(Session::read(&CHROME.replace('\r', "")).unwrap(), s);
        assert_eq!(s.bundles(), vec![vec!["0", "1"]]);
        assert_eq!(s.media.len(), 2);
        let (audio, data) = (&s.media[0], &s.media[1]);
        assert_eq!((audio.kind.as_str(), audio.port, audio.proto.as_str(), audio.direction()), ("audio", 9, "UDP/TLS/RTP/SAVPF", "recvonly"));
        assert_eq!(audio.fmts, ["111", "63"]);
        assert_eq!((data.attr("mid"), data.attr("sctp-port"), data.attr("max-message-size"), data.direction()), (Some("1"), Some("5000"), Some("262144"), "sendrecv"));
        assert_eq!(data.attr("end-of-candidates"), Some(""));
        assert_eq!((s.of(data, "ice-ufrag"), s.of(data, "setup")), (Some("Nq3P"), Some("actpass")));
        let prints = s.fingerprints(data);
        assert_eq!((prints.len(), prints[0].0.as_str(), prints[0].1.len(), prints[0].1[0]), (1, "sha-256", 32, 0x7B));
        assert_eq!(data.attrs("candidate").count(), 1);
        // What the session says holds for a medium that does not say otherwise.
        let s = Session::read("v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\na=ice-ufrag:abcd\r\na=fingerprint:sha-256 7B:8B:F0:65:5F:78:E2:51:3B:AC:6F:F3:3F:46:1B:35:DC:B8:5F:64:1A:24:C2:43:F0:A1:58:D0:A1:2C:19:08\r\nm=application 9/2 UDP/DTLS/SCTP webrtc-datachannel\r\n").unwrap();
        assert_eq!((s.of(&s.media[0], "ice-ufrag"), s.fingerprints(&s.media[0]).len(), s.media[0].ports), (Some("abcd"), 1, Some(2)));
        assert!(s.write().contains("m=application 9/2 UDP/DTLS/SCTP webrtc-datachannel\r\n"));
    }

    #[test]
    fn what_is_not_a_description_is_refused() {
        let head = "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\n";
        assert!(Session::read(head).is_ok());
        for bad in [
            "", "v=1\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\n", "o=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\n", "v=0\r\ns=-\r\nt=0 0\r\n", "v=0\r\no=- 1 1 IN IP4\r\ns=-\r\nt=0 0\r\n",
            "v=0\r\no=- x 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\n", "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\n", "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\nt=0 0\r\n", "invalid", "v=0\r\n\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\n",
        ] {
            assert!(Session::read(bad).is_err(), "{bad:?}");
        }
        for (bad, why) in [
            ("m=application\r\n", "m="), ("m=application 9 UDP/DTLS/SCTP\r\n", "m="), ("m=application 99999 UDP/DTLS/SCTP x\r\n", "m="), ("m=application nine UDP/DTLS/SCTP x\r\n", "m="),
            ("m=audio 9 UDP//RTP 0\r\n", "m="), ("m=audio  9 RTP 0\r\n", "m="), ("m=audio 9/x RTP 0\r\n", "ports"), ("x\r\n", "x=value"), ("=x\r\n", "x=value"), ("q=what\r\n", "may not be there"),
            ("a=\r\n", "attribute"), ("a=bad name:1\r\n", "attribute"), ("a=setup:sideways\r\n", "attribute"), ("a=ice-ufrag:ab\r\n", "attribute"), ("a=ice-ufrag:ab cd\r\n", "attribute"),
            ("a=ice-pwd:tooshort\r\n", "attribute"), ("a=fingerprint:sha-256 zz\r\n", "attribute"), ("a=fingerprint:sha-256\r\n", "attribute"), ("a=sctp-port:70000\r\n", "attribute"),
            ("a=max-message-size:-1\r\n", "attribute"), ("a=candidate:1 1 udp 0 1.2.3.4 5 typ host\r\n", "attribute"), ("a=mid:a b\r\n", "attribute"), ("m=audio 9 RTP 0\r\nt=0 0\r\n", "may not be there"),
            ("m=audio 9 RTP 0\r\nv=0\r\n", "may not be there"),
        ] {
            let e = Session::read(&format!("{head}{bad}")).expect_err(bad);
            assert!(e.contains(why) && e.starts_with("line 5") || e.starts_with("line 6"), "{bad:?}: {e}");
        }
        // Too long, too many media, strange bytes: refused, with no panic.
        assert!(Session::read(&format!("{head}{}", "a=x\r\n".repeat(200_000))).is_err());
        assert!(Session::read(&format!("{head}{}", "m=audio 9 RTP 0\r\n".repeat(300))).is_err());
        assert!(Session::read(&format!("{head}a=x:\0\r\n")).is_err());
        let mut noise = String::new();
        for i in 0..2000u32 {
            noise.push(char::from_u32(i.wrapping_mul(2_654_435_761) % 0x250).unwrap_or('\n'));
            let _ = Session::read(&noise);
            let _ = Session::read(&format!("{head}{noise}"));
            let _ = Candidate::read(&format!("candidate:{noise}"));
        }
    }

    #[test]
    fn candidates_are_read_as_the_grammar_says() {
        let c = Candidate::read("candidate:1905690388 1 udp 2113937151 192.168.0.1 58041 typ host generation 0 ufrag thC8 network-cost 50").unwrap();
        assert_eq!((c.foundation.as_str(), c.component, c.protocol.as_str(), c.priority, c.address.as_str(), c.port, c.kind.as_str()), ("1905690388", 1, "udp", 2113937151, "192.168.0.1", 58041, "host"));
        assert_eq!((c.tcp_type.as_deref(), c.related.clone(), c.get("ufrag"), c.get("generation")), (None, None, Some("thC8"), Some("0")));
        assert_eq!(c.write(), "candidate:1905690388 1 udp 2113937151 192.168.0.1 58041 typ host generation 0 ufrag thC8 network-cost 50");
        let c = Candidate::read("candidate:435653019 2 tcp 1845501695 192.168.0.196 4444 typ srflx raddr www.example.com rport 22222 tcptype active").unwrap();
        assert_eq!((c.component, c.protocol.as_str(), c.kind.as_str(), c.tcp_type.as_deref(), c.related.clone()), (2, "tcp", "srflx", Some("active"), Some(("www.example.com".to_string(), 22222))));
        assert_eq!(Candidate::read(&c.write()), Some(c));
        let c = Candidate::read("candidate:1 1 TCP 100 2001:db8::1 5678 typ HOST tcptype ACTIVE").unwrap();
        assert_eq!((c.protocol.as_str(), c.kind.as_str(), c.tcp_type.as_deref(), c.address.as_str()), ("tcp", "host", Some("active"), "2001:db8::1"));
        assert!(Candidate::read("candidate:1 1 udp 2113937151 abcd1234.local 58041 typ host").is_some());
        assert!(Candidate::read("candidate:1 1 tcp 100 1.2.3.4 5678 typ relay raddr 5.6.7.8 rport 9").is_some());
        for bad in [
            "foobar", "candidate", "candidate:", "candidate:1 1 udp 100 1.2.3.4 5678 host", "candidate:1 1 udp", "candidate:1 1 udp 100 1.2.3.4 5678", "candidate:1 abc udp 100 1.2.3.4 5678 typ host",
            "candidate:1 1 udp abc 1.2.3.4 5678 typ host", "candidate:1 1 udp 100 1.2.3.4 abc typ host", "candidate:1 0 udp 100 1.2.3.4 5678 typ host", "candidate:1 257 udp 100 1.2.3.4 5678 typ host",
            "candidate:1 1 udp 100 1.2.3.4 5678 typ srflx", "candidate:1 1 udp 100 1.2.3.4 5678 typ srflx raddr 5.6.7.8", "candidate:1 1abc udp 100 1.2.3.4 5678 typ host", "candidate:1 1 udp 100abc 1.2.3.4 5678 typ host",
            "candidate:1 1 udp 100 1.2.3.4 5678abc typ host", "candidate:1 1 udp 100 1.2.3.4 5678 typ srflx raddr 5.6.7.8 rport 9012abc", "candidate:1 1 udp 0 1.2.3.4 5678 typ host", "candidate:1 1 udp 99999999999 1.2.3.4 5678 typ host",
            "candidate:1 1 udp 2147483648 1.2.3.4 5678 typ host", "candidate:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 1 udp 100 1.2.3.4 5678 typ host", "candidate:foo-bar 1 udp 100 1.2.3.4 5678 typ host", "candidate:foo=bar 1 udp 100 1.2.3.4 5678 typ host",
            "a=candidate:1 1 udp 100 1.2.3.4 5678 typ host", " candidate:1 1 udp 100 1.2.3.4 5678 typ host", "candidate :1 1 udp 100 1.2.3.4 5678 typ host", "candidate: 1 1 udp 100 1.2.3.4 5678 typ host",
            "candidate:1 1 tcp 100 1.2.3.4 5678 typ host", "candidate:1 1 tcp 100 1.2.3.4 5678 typ host tcptype", "candidate:1 1 tcp 100 1.2.3.4 5678 typ host tcptype connect",
            "candidate:1 1 tcp 100 1.2.3.4 5678 typ host generation 0 tcptype active", "candidate:1 1 udp 100 1.2.3.4 70000 typ host", "candidate:1 1 sctp 100 1.2.3.4 5678 typ host", "candidate:1 1 udp 100 1.2.3.4 5678 typ host odd",
        ] {
            assert_eq!(Candidate::read(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_addresses_of_servers_are_read_strictly() {
        let s = |u: &str| Server::read(u);
        assert_eq!(s("stun:stun1.example.net"), Some(Server { turn: false, secure: false, host: "stun1.example.net".into(), port: 3478, tcp: false }));
        assert_eq!(s("turns:turn.example.org"), Some(Server { turn: true, secure: true, host: "turn.example.org".into(), port: 5349, tcp: true }));
        assert_eq!(s("turn:turn.example.org:3479?transport=tcp").map(|s| (s.port, s.tcp)), Some((3479, true)));
        assert_eq!(s("TURN:192.0.2.7?transport=udp").map(|s| (s.host, s.tcp)), Some(("192.0.2.7".into(), false)));
        assert_eq!(s("stun:[2001:db8::1]:3478").map(|s| (s.host, s.port)), Some(("2001:db8::1".into(), 3478)));
        assert_eq!(s("stun:[2001:db8::1]").map(|s| s.port), Some(3478));
        for bad in [
            "", "relative-url", "http://example.com", "turn://example.org/foo?x=y", "stun://example.org/foo?x=y", "stun:", "stun::8191", "turn:", "turn::8191", "stun:example.org:131071", "turn:example.org:131071",
            "stun:2001:4860:4860::8888", "turn:2001:4860:4860::8888", "stun:::ffff:192.0.2.128", "turn:::ffff:192.0.2.128", "stun:example.org#frag", "turn:example.org#frag", "stun:user@example.org", "turn:user@example.org",
            "stun:example.org/", "turn:example.org/", "stun:example.org\\", "turn:example.org\\", "stun:example.org/path", "turn:example.org/path", "stun:example.org\\path", "turn:example.org\\path", "stun:example.org?foo=bar",
            "stun:example.org?transport=udp", "turn:example.org?foo=bar", "turn:example.org?transport=datachannel", "turn:example.org?transport=", "stun:example.org:", "stun:example.org:0", "stun:[::1", "stun:[nonsense]", "stun:[::1]x",
        ] {
            assert_eq!(s(bad), None, "{bad}");
        }
    }
}
