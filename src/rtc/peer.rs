//! The network side of one peer connection: a socket, and on it ICE, then DTLS, then SCTP with
//! the data channels. It has a thread of its own (`run`) that the page gives orders to and hears
//! from, as it does with a WebSocket.
//!
//! `Peer` itself does no I/O and reads no clock, so that two of them can be joined in a test.
//!
//! What the page may learn and reach is decided here (RFC 8828): one socket on the wildcard
//! address, so only the interface of the default route is ever used; that interface's address is
//! given to the page as a name made up for the occasion, never as the address; with the policy
//! `relay`, or a proxy set for the browser, nothing is gathered or sent at all; and nothing of the
//! application's is sent anywhere before the other side has answered a check, nor after it has
//! stopped answering them (RFC 7675).

use super::cert::Certificate;
use super::dtls::{self, Dtls};
use super::ice::{self, Agent, Kind};
use super::sctp::{self, Association, Effort};
use super::sdp::Candidate;
use super::{dcep, stun};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the thread tells the page: text is an event as JSON, bytes are a message on a channel.
pub enum Said {
    Text(String),
    Bytes(Vec<u8>),
}

pub struct Setup {
    pub ufrag: String,
    pub pwd: String,
    pub cert: Arc<Certificate>,
    pub controlling: bool,
    /// May the address of this machine be a candidate (under a made-up name)?
    pub hosts: bool,
    /// How many STUN servers will be asked for the address the world sees.
    pub servers: usize,
}

struct Remote {
    /// We are the client of the DTLS handshake.
    client: bool,
    fingerprints: Vec<(String, Vec<u8>)>,
    port: u16,
}

#[derive(Default)]
struct Channel {
    effort: Effort,
    negotiated: bool,
    open: bool,
    /// Asked to close, from either end.
    closing: bool,
    ours_reset: bool,
    theirs_reset: bool,
    /// Bytes of the page's that went out and that it was not told of yet.
    gone: usize,
    /// Bytes of our own (the announcement, its answer) that are not the page's.
    hidden: usize,
    label: String,
    protocol: String,
    /// How many bytes its names take, if the other side opened it.
    names: usize,
    announced: bool,
}

/// A question to a STUN server.
struct Query {
    to: SocketAddr,
    id: [u8; 12],
    tries: u32,
    next: Instant,
}

/// The size of the largest message taken on a data channel, as descriptions say it.
pub const MAX_MESSAGE: usize = 262_144;
/// How many channels there may be before more from the other side are refused, how much their names
/// may take in all, and how many of its candidates' names are looked up.
const MOST_CHANNELS: usize = 2048;
const MOST_NAMES: usize = 1 << 20;
const MOST_STRANGERS: usize = 8;
pub const SCTP_PORT: u16 = 5000;

pub struct Peer {
    setup: Setup,
    agent: Agent,
    dtls: Option<Dtls>,
    sctp: Option<Association>,
    remote: Option<Remote>,
    /// Where our socket is, as the other side may be told: the address, and its made-up name.
    host: Option<(SocketAddr, String)>,
    channels: HashMap<u16, Channel>,
    queries: Vec<Query>,
    unresolved: usize,
    gathered: bool,
    /// Datagrams of the handshake that came before a way was chosen.
    early: Vec<Vec<u8>>,
    /// Names in the other side's candidates that somebody has to look up: with the port and the rank.
    pub strangers: Vec<(String, u16, u32)>,
    asked_names: usize,
    /// Bytes and datagrams sent to the chosen far end, and got from it.
    counts: [u64; 4],

    ice_state: ice::State,
    dtls_state: dtls::State,
    sctp_up: bool,
    chosen: Option<SocketAddr>,
    /// What a STUN server said our address is, with the foundation of the candidate that told of it.
    mapped: Option<(SocketAddr, u32)>,
    /// The other side's candidates that the page told of, by where they lead.
    told: Vec<(SocketAddr, String)>,
    pub out: Vec<(SocketAddr, Vec<u8>)>,
    pub said: Vec<Said>,
    pub stopped: bool,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
    b
}

impl Peer {
    /// `host`: where the socket is, if there is one.
    pub fn new(setup: Setup, host: Option<SocketAddr>) -> Peer {
        let agent = Agent::new(&setup.ufrag, &setup.pwd, setup.controlling);
        let name = random::<16>().iter().map(|b| format!("{b:02x}")).collect::<String>();
        let name = format!("{}-{}-{}-{}-{}.local", &name[..8], &name[8..12], &name[12..16], &name[16..20], &name[20..]);
        let unresolved = if host.is_some() { setup.servers } else { 0 };
        Peer { setup, agent, dtls: None, sctp: None, remote: None, host: host.map(|h| (h, name)), channels: HashMap::new(), queries: Vec::new(), unresolved, gathered: false, early: Vec::new(), strangers: Vec::new(), asked_names: 0, counts: [0; 4], ice_state: ice::State::New, dtls_state: dtls::State::New, sctp_up: false, chosen: None, mapped: None, told: Vec::new(), out: Vec::new(), said: Vec::new(), stopped: false }
    }

    fn tell(&mut self, v: Value) {
        self.said.push(Said::Text(v.to_string()));
    }

    /// Begin gathering: the machine's own address, under a name.
    pub fn start(&mut self, now: Instant) {
        self.tell_host();
        self.pump(now);
    }

    fn tell_host(&mut self) {
        if let (Some((at, name)), true) = (&self.host, self.setup.hosts) {
            super::names::put(name, at.ip());
            let c = format!("candidate:1 1 udp {} {name} {} typ host ufrag {}", ice::priority(Kind::Host, 65535), at.port(), self.setup.ufrag);
            self.tell(json!({ "e": "candidate", "c": c }));
        }
    }

    /// The address of a STUN server is known (or it has none).
    pub fn resolved(&mut self, server: Option<SocketAddr>, now: Instant) {
        self.unresolved = self.unresolved.saturating_sub(1);
        if let Some(to) = server.filter(|s| s.is_ipv4() && ice::may_ask(s) && !self.stopped) {
            self.queries.push(Query { to, id: random(), tries: 0, next: now });
        }
        self.pump(now);
    }

    /// An order from the page.
    pub fn order(&mut self, text: &str, now: Instant) {
        let Ok(o) = serde_json::from_str::<Value>(text) else { return };
        let str_of = |k: &str| o[k].as_str().unwrap_or("").to_string();
        match o["op"].as_str().unwrap_or("") {
            "remote" => {
                let fingerprints = o["fingerprints"].as_array().map(|a| a.iter().filter_map(|f| Some((f[0].as_str()?.to_ascii_lowercase(), super::sdp::fingerprint(f[1].as_str()?)?))).collect()).unwrap_or_default();
                if self.remote.is_none() {
                    self.remote = Some(Remote { client: o["client"].as_bool().unwrap_or(false), fingerprints, port: o["port"].as_u64().unwrap_or(SCTP_PORT as u64) as u16 });
                }
                self.agent.set_remote(&str_of("ufrag"), &str_of("pwd"), now);
            }
            // This side starts over with another name and password; the socket stays, so what there is
            // to be found is told again under them.
            "local" => {
                self.agent.set_local(&str_of("ufrag"), &str_of("pwd"));
                (self.setup.ufrag, self.setup.pwd) = (str_of("ufrag"), str_of("pwd"));
                self.tell_host();
                if let Some((mapped, rank)) = self.mapped {
                    self.tell_mapped(mapped, rank);
                }
                self.gathered = false;
            }
            "candidate" => {
                let Some(c) = Candidate::read(&str_of("c")) else { return };
                // A name is one of this browser's own, or one the system is asked about.
                let ip = c.address.parse::<IpAddr>().ok().or_else(|| super::names::get(&c.address));
                if let (Some(ip), "udp", 1) = (ip, c.protocol.as_str(), c.component) {
                    self.agent.add_remote(SocketAddr::new(ip, c.port), c.priority, now);
                    if self.told.len() < ice::MOST_PAIRS {
                        self.told.push((SocketAddr::new(ip, c.port), str_of("c")));
                    }
                } else if ip.is_none() && c.protocol == "udp" && c.component == 1 && super::names::made_up(&c.address) && self.host.is_some() && self.asked_names < MOST_STRANGERS {
                    self.asked_names += 1;
                    self.strangers.push((c.address.clone(), c.port, c.priority));
                }
            }
            "end" => self.agent.all_told = true,
            "channel" => {
                let sid = o["sid"].as_u64().unwrap_or(65535) as u16;
                let effort = Effort { unordered: o["unordered"].as_bool().unwrap_or(false), retransmits: o["retransmits"].as_u64().map(|n| n.min(65535) as u16), lifetime: o["lifetime"].as_u64().map(Duration::from_millis) };
                let ch = Channel { effort, negotiated: o["negotiated"].as_bool().unwrap_or(false), label: str_of("label"), protocol: str_of("protocol"), ..Channel::default() };
                if sid < 65535 && !self.channels.contains_key(&sid) && self.channels.len() < 65535 {
                    self.channels.insert(sid, ch);
                    self.announce(now);
                }
            }
            "close" => {
                let sid = o["sid"].as_u64().unwrap_or(65535) as u16;
                self.close_channel(sid, now);
            }
            "read" => {
                if let Some(s) = &mut self.sctp {
                    s.read(o["n"].as_u64().unwrap_or(0) as usize, now);
                }
            }
            "stats" => {
                let [sent, packets, got, got_packets] = self.counts;
                let trip = self.agent.trip.map(|t| t.as_secs_f64());
                self.tell(json!({ "e": "stats", "far": self.far(), "bytesSent": sent, "packetsSent": packets, "bytesReceived": got, "packetsReceived": got_packets, "asked": self.agent.sent, "answers": self.agent.answers, "trip": trip }));
            }
            "stop" => self.stop(now),
            _ => {}
        }
        self.pump(now);
    }

    fn close_channel(&mut self, sid: u16, now: Instant) {
        let Some(ch) = self.channels.get_mut(&sid) else { return };
        if ch.closing {
            return;
        }
        ch.closing = true;
        match &mut self.sctp {
            Some(s) if s.state() == sctp::State::Established && ch.announced => s.reset(sid, now),
            // Nothing was ever said on it: there is nothing to reset.
            _ => {
                self.channels.remove(&sid);
                self.tell(json!({ "e": "closed", "sid": sid }));
            }
        }
    }

    /// A name in one of the other side's candidates was looked up.
    pub fn found(&mut self, at: SocketAddr, priority: u32, now: Instant) {
        if !self.stopped {
            self.agent.add_remote(at, priority, now);
            self.pump(now);
        }
    }

    /// A message from the page for a channel: the stream, whether it is text (0) or not (1), and the bytes.
    pub fn message(&mut self, bytes: &[u8], now: Instant) {
        let [hi, lo, kind, data @ ..] = bytes else { return };
        let sid = u16::from_be_bytes([*hi, *lo]);
        let (Some(ch), Some(s)) = (self.channels.get(&sid), &mut self.sctp) else { return };
        let ppid = match (*kind, data.is_empty()) {
            (0, false) => dcep::TEXT,
            (0, true) => dcep::EMPTY_TEXT,
            (_, false) => dcep::BINARY,
            (_, true) => dcep::EMPTY_BINARY,
        };
        let sent = ch.open && !ch.closing && s.send(sid, ppid, if data.is_empty() { vec![0] } else { data.to_vec() }, ch.effort, now);
        if !sent || data.is_empty() {
            // Nothing of it will be reported as gone out; say so now, for the page's count.
            if data.is_empty() {
                if let Some(ch) = self.channels.get_mut(&sid) {
                    ch.hidden += sent as usize;
                }
            }
            self.tell(json!({ "e": "sent", "sid": sid, "bytes": data.len() }));
        }
        self.pump(now);
    }

    /// Tell the other side of the channels it does not know of yet, once there is a way to.
    fn announce(&mut self, now: Instant) {
        let Some(s) = self.sctp.as_mut().filter(|s| s.state() == sctp::State::Established) else { return };
        let mut opened = Vec::new();
        for (sid, ch) in self.channels.iter_mut().filter(|c| !c.1.announced) {
            ch.announced = true;
            if ch.negotiated {
                ch.open = true;
                opened.push(*sid);
                continue;
            }
            let open = dcep::Open { unordered: ch.effort.unordered, retransmits: ch.effort.retransmits.map(u32::from), lifetime: ch.effort.lifetime.map(|d| d.as_millis() as u32), priority: 256, label: ch.label.clone(), protocol: ch.protocol.clone() }.write();
            ch.hidden += open.len();
            s.send(*sid, dcep::CONTROL, open, Effort::default(), now);
        }
        opened.sort_unstable();
        for sid in opened {
            self.tell(json!({ "e": "open", "sid": sid }));
        }
    }

    fn stop(&mut self, now: Instant) {
        if self.stopped {
            return;
        }
        if let Some(s) = &mut self.sctp {
            s.close();
        }
        self.carry(now);
        if let Some(d) = &mut self.dtls {
            d.close();
        }
        self.carry(now);
        self.agent.close();
        if let Some((_, name)) = &self.host {
            super::names::drop(name);
        }
        self.stopped = true;
    }

    /// A datagram arrived on the socket.
    pub fn packet(&mut self, from: SocketAddr, bytes: &[u8], now: Instant) {
        if self.stopped {
            return;
        }
        if stun::looks_like(bytes) {
            // An answer from a STUN server, or a check.
            if let Some(i) = self.queries.iter().position(|q| q.to == from && bytes[8..20] == q.id) {
                let q = self.queries.swap_remove(i);
                let mapped = stun::read(bytes).filter(|r| r.message.class == stun::Class::Success).and_then(|r| r.message.address(stun::XOR_MAPPED_ADDRESS));
                if let (Some(mapped), Some((host, _))) = (mapped, &self.host) {
                    // Behind no NAT, it is the address that may not be told: nothing new is learnt.
                    if mapped.ip() != host.ip() && mapped.is_ipv4() {
                        self.mapped = Some((mapped, 2 + q.tries));
                        self.tell_mapped(mapped, 2 + q.tries);
                    }
                }
            } else {
                self.agent.handle(from, bytes, now);
            }
        } else if matches!(bytes.first(), Some(20..=63)) {
            if self.chosen == Some(from) {
                self.counts[2] += bytes.len() as u64;
                self.counts[3] += 1;
            }
            // DTLS, from the far end that was chosen, or kept until one is.
            match (&mut self.dtls, self.chosen) {
                (Some(d), Some(to)) if to == from || self.agent.knows(&from) => d.handle(bytes, now),
                (None, _) if self.early.len() < 4 && bytes.len() <= 2048 && self.agent.knows(&from) => self.early.push(bytes.to_vec()),
                _ => {}
            }
        }
        self.pump(now);
    }

    /// The address the world sees, as a STUN server told it.
    fn tell_mapped(&mut self, mapped: SocketAddr, foundation: u32) {
        let c = format!("candidate:{foundation} 1 udp {} {} {} typ srflx raddr 0.0.0.0 rport 0 ufrag {}", ice::priority(Kind::Srflx, 65535), mapped.ip(), mapped.port(), self.setup.ufrag);
        self.tell(json!({ "e": "candidate", "c": c }));
    }

    /// The other side's candidate that is in use, as the page gave it, if it did.
    fn far(&self) -> Option<&str> {
        self.told.iter().find(|t| Some(t.0) == self.chosen).map(|t| t.1.as_str())
    }

    /// When to call `tick` at the latest.
    pub fn deadline(&mut self, now: Instant) -> Instant {
        let mut at = self.agent.tick(now);
        self.out.append(&mut self.agent.out);
        for t in [self.dtls.as_ref().and_then(|d| d.deadline()), self.sctp.as_ref().and_then(|s| s.deadline()), self.queries.iter().map(|q| q.next).min()].into_iter().flatten() {
            at = at.min(t);
        }
        at.max(now + Duration::from_millis(1))
    }

    pub fn tick(&mut self, now: Instant) {
        if self.stopped {
            return;
        }
        // Questions to STUN servers: three times, then that server is given up.
        let mut i = 0;
        while i < self.queries.len() {
            let q = &mut self.queries[i];
            if q.next <= now {
                if q.tries >= 3 {
                    self.queries.swap_remove(i);
                    continue;
                }
                q.tries += 1;
                q.next = now + Duration::from_millis(400) * (1 << q.tries);
                let ask = stun::Message::new(stun::BINDING, stun::Class::Request, q.id).write(None, true);
                self.out.push((q.to, ask));
            }
            i += 1;
        }
        if let Some(d) = &mut self.dtls {
            d.tick(now);
        }
        if let Some(s) = &mut self.sctp {
            s.tick(now);
        }
        self.pump(now);
    }

    /// Move what the layers have for each other, and tell the page what changed.
    fn pump(&mut self, now: Instant) {
        if self.stopped {
            return;
        }
        self.agent.tick(now);
        self.out.append(&mut self.agent.out);
        if !self.gathered && self.unresolved == 0 && self.queries.is_empty() {
            self.gathered = true;
            self.tell(json!({ "e": "gathered" }));
        }
        if self.agent.state() != self.ice_state {
            self.ice_state = self.agent.state();
            self.tell(json!({ "e": "ice", "state": self.ice_state.name() }));
        }
        if self.agent.chosen() != self.chosen {
            self.chosen = self.agent.chosen();
            if let (Some(to), Some((host, _))) = (self.chosen, &self.host) {
                let pair = json!({ "e": "pair", "port": host.port(), "far": self.far(), "farPort": to.port() });
                self.tell(pair);
            }
        }
        // The handshake begins when there is a way and it is known whose certificate to expect.
        if let (None, Some(r), Some(_)) = (&self.dtls, &self.remote, self.chosen) {
            let mut d = Dtls::new(r.client, self.setup.cert.clone(), r.fingerprints.clone());
            d.start(now);
            for early in std::mem::take(&mut self.early) {
                d.handle(&early, now);
            }
            self.dtls = Some(d);
        }
        self.carry(now);
        let state = self.dtls.as_ref().map_or(dtls::State::New, |d| d.state());
        if state != self.dtls_state {
            self.dtls_state = state;
            let error = self.dtls.as_ref().map_or(String::new(), |d| d.error.clone());
            let role = self.dtls.as_ref().map_or("", |d| if d.is_client() { "client" } else { "server" });
            let cert = self.dtls.as_ref().filter(|_| state == dtls::State::Connected).map(|d| super::api::base64(d.peer_certificate()));
            self.tell(json!({ "e": "dtls", "state": state.name(), "error": error, "role": role, "cert": cert }));
            match state {
                dtls::State::Connected => {
                    let mut s = Association::new(SCTP_PORT, self.remote.as_ref().map_or(SCTP_PORT, |r| r.port), MAX_MESSAGE, now);
                    s.start(now);
                    self.sctp = Some(s);
                    self.carry(now);
                }
                dtls::State::Closed | dtls::State::Failed => {
                    if let Some(s) = &mut self.sctp {
                        s.close();
                    }
                    self.events(now);
                }
                _ => {}
            }
        }
    }

    /// Datagrams between the layers and out, until nobody has anything more to say.
    fn carry(&mut self, now: Instant) {
        for _ in 0..64 {
            let mut moved = false;
            if let (Some(d), Some(s)) = (&mut self.dtls, &mut self.sctp) {
                while let Some(p) = d.inbox.pop_front() {
                    s.handle(&p, now);
                    moved = true;
                }
                for p in std::mem::take(&mut s.out) {
                    d.send(&p);
                    moved = true;
                }
            }
            if let Some(d) = &mut self.dtls {
                let out = std::mem::take(&mut d.out);
                // Only to who has said, and goes on saying, that it wants to hear from us.
                if let Some(to) = self.chosen.filter(|_| self.agent.consents(now)) {
                    for p in out {
                        self.counts[0] += p.len() as u64;
                        self.counts[1] += 1;
                        self.out.push((to, p));
                    }
                }
            }
            moved |= self.events(now);
            if !moved {
                break;
            }
        }
    }

    /// What the association has to tell. Answers whether there was anything.
    fn events(&mut self, now: Instant) -> bool {
        let mut any = false;
        while let Some(e) = self.sctp.as_mut().and_then(|s| s.events.pop_front()) {
            any = true;
            match e {
                sctp::Event::Connected => {
                    self.sctp_up = true;
                    self.tell(json!({ "e": "sctp", "state": "connected" }));
                    self.announce(now);
                }
                sctp::Event::Closed(error, cause) => {
                    self.sctp_up = false;
                    self.channels.clear();
                    self.tell(json!({ "e": "sctp", "state": "closed", "error": error, "cause": cause }));
                }
                sctp::Event::Message { stream, ppid, data } => self.heard(stream, ppid, data, now),
                sctp::Event::Sent { stream, bytes } => {
                    let Some(ch) = self.channels.get_mut(&stream) else { continue };
                    let ours = ch.hidden.min(bytes);
                    ch.hidden -= ours;
                    // Told in lumps, and at the end: not for every packet.
                    ch.gone += bytes - ours;
                    let empty = self.sctp.as_ref().is_none_or(|s| !s.waiting(stream));
                    if ch.gone >= 32 * 1024 || (ch.gone > 0 && empty) {
                        let gone = std::mem::take(&mut ch.gone);
                        self.tell(json!({ "e": "sent", "sid": stream, "bytes": gone }));
                    }
                }
                sctp::Event::ResetDone(streams) => {
                    for sid in streams {
                        let Some(ch) = self.channels.get_mut(&sid) else { continue };
                        ch.ours_reset = true;
                        if ch.theirs_reset {
                            self.channels.remove(&sid);
                            self.tell(json!({ "e": "closed", "sid": sid }));
                        }
                    }
                }
                sctp::Event::Reset(streams) => {
                    for sid in streams {
                        let Some(ch) = self.channels.get_mut(&sid) else { continue };
                        ch.theirs_reset = true;
                        if ch.ours_reset {
                            self.channels.remove(&sid);
                            self.tell(json!({ "e": "closed", "sid": sid }));
                        } else if !ch.closing {
                            // The other side closes the channel: so do we (RFC 8831, 6.7).
                            ch.closing = true;
                            self.tell(json!({ "e": "closing", "sid": sid }));
                            if let Some(s) = &mut self.sctp {
                                s.reset(sid, now);
                            }
                        }
                    }
                }
            }
        }
        any
    }

    /// A message arrived on a stream.
    fn heard(&mut self, sid: u16, ppid: u32, data: Vec<u8>, now: Instant) {
        if ppid == dcep::CONTROL {
            match dcep::read(&data) {
                Some(dcep::Message::Ack) => {
                    if let Some(ch) = self.channels.get_mut(&sid).filter(|c| !c.open && !c.negotiated) {
                        ch.open = true;
                        self.tell(json!({ "e": "open", "sid": sid }));
                    }
                }
                Some(dcep::Message::Open(open)) => {
                    if sid == 65535 || self.channels.contains_key(&sid) {
                        return;
                    }
                    let names = open.label.len() + open.protocol.len();
                    if self.channels.len() >= MOST_CHANNELS || self.channels.values().map(|c| c.names).sum::<usize>() + names > MOST_NAMES {
                        if let Some(s) = &mut self.sctp {
                            s.reset(sid, now);
                        }
                        return;
                    }
                    let effort = Effort { unordered: open.unordered, retransmits: open.retransmits.map(|n| n.min(65535) as u16), lifetime: open.lifetime.map(|ms| Duration::from_millis(ms as u64)) };
                    self.channels.insert(sid, Channel { effort, open: true, announced: true, hidden: 1, names, ..Channel::default() });
                    if let Some(s) = &mut self.sctp {
                        s.send(sid, dcep::CONTROL, dcep::ack(), Effort::default(), now);
                    }
                    self.tell(json!({ "e": "channel", "sid": sid, "label": open.label, "protocol": open.protocol, "unordered": open.unordered, "retransmits": open.retransmits.map(|n| n.min(65535)), "lifetime": open.lifetime.map(|n| n.min(65535)) }));
                }
                None => {}
            }
            return;
        }
        let len = data.len();
        let read = |p: &mut Peer| if let Some(s) = &mut p.sctp { s.read(len, now) };
        let Some(ch) = self.channels.get_mut(&sid) else { return read(self) };
        if !ch.open {
            // The other side uses the channel, so it has it: its answer is on the way, or was overtaken.
            ch.open = true;
            self.tell(json!({ "e": "open", "sid": sid }));
        }
        let (kind, data) = match ppid {
            dcep::TEXT | 54 => (0, data),
            dcep::BINARY | 52 => (1, data),
            dcep::EMPTY_TEXT => (0, Vec::new()),
            dcep::EMPTY_BINARY => (1, Vec::new()),
            _ => return read(self),
        };
        let mut m = sid.to_be_bytes().to_vec();
        m.push(kind);
        m.extend_from_slice(&data);
        self.said.push(Said::Bytes(m));
    }
}

/// What reaches the thread of a peer connection.
pub enum Input {
    Order(String),
    Message(Vec<u8>),
    Packet(SocketAddr, Vec<u8>),
    Resolved(Option<SocketAddr>),
    /// Where a name in a candidate leads, and the candidate's rank.
    Found(SocketAddr, u32),
    Gone,
}

/// Run a peer connection's network side until the page stops it or goes away. `inputs` brings the
/// page's orders (and what the helper threads here add to them through `more`).
pub fn run(setup: Setup, udp: bool, servers: Vec<(String, u16)>, more: std::sync::mpsc::Sender<Input>, inputs: std::sync::mpsc::Receiver<Input>, tell: impl Fn(Said)) {
    use std::net::{ToSocketAddrs, UdpSocket};
    use std::sync::atomic::{AtomicBool, Ordering};
    let socket = if udp { UdpSocket::bind("0.0.0.0:0").ok() } else { None };
    // Which of this machine's addresses leads to the world: nothing is sent to find out.
    let host = socket.as_ref().and_then(|s| {
        let port = s.local_addr().ok()?.port();
        let probe = UdpSocket::bind("0.0.0.0:0").ok()?;
        let ip = probe.connect("192.0.2.1:9").ok().and_then(|_| probe.local_addr().ok()).map(|a| a.ip()).filter(|ip| !ip.is_unspecified());
        Some(SocketAddr::new(ip.unwrap_or(IpAddr::from([127, 0, 0, 1])), port))
    });
    let over = Arc::new(AtomicBool::new(false));
    if let Some(reader) = socket.as_ref().and_then(|s| s.try_clone().ok()) {
        let (over, more) = (over.clone(), more.clone());
        let _ = reader.set_read_timeout(Some(Duration::from_millis(300)));
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 65536];
            while !over.load(Ordering::Relaxed) {
                // An error here is a wait that ran out, or the system's word that something sent
                // earlier reached nobody: neither ends the listening.
                if let Ok((n, from)) = reader.recv_from(&mut buf) {
                    if more.send(Input::Packet(from, buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
            }
        });
    }
    let asked = if socket.is_some() { servers } else { Vec::new() };
    let mut peer = Peer::new(Setup { servers: asked.len(), ..setup }, host);
    for (name, port) in asked {
        let more = more.clone();
        std::thread::spawn(move || {
            let at = (name.as_str(), port).to_socket_addrs().ok().and_then(|mut a| a.find(|a| a.is_ipv4()));
            let _ = more.send(Input::Resolved(at));
        });
    }
    let mut now = Instant::now();
    peer.start(now);
    loop {
        for (to, bytes) in peer.out.drain(..) {
            if let Some(s) = &socket {
                let _ = s.send_to(&bytes, to);
            }
        }
        peer.said.drain(..).for_each(&tell);
        for (name, port, priority) in peer.strangers.drain(..) {
            let more = more.clone();
            std::thread::spawn(move || {
                if let Some(at) = (name.as_str(), port).to_socket_addrs().ok().and_then(|mut a| a.find(|a| a.is_ipv4())) {
                    let _ = more.send(Input::Found(at, priority));
                }
            });
        }
        if peer.stopped {
            break;
        }
        let wait = peer.deadline(now).saturating_duration_since(now).min(Duration::from_secs(2));
        let got = inputs.recv_timeout(wait);
        now = Instant::now();
        match got {
            Ok(Input::Order(text)) => peer.order(&text, now),
            Ok(Input::Message(bytes)) => peer.message(&bytes, now),
            Ok(Input::Packet(from, bytes)) => peer.packet(from, &bytes, now),
            Ok(Input::Resolved(at)) => peer.resolved(at, now),
            Ok(Input::Found(at, priority)) => peer.found(at, priority, now),
            Ok(Input::Gone) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => peer.stop(now),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        peer.tick(now);
    }
    over.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(ufrag: &str, controlling: bool) -> Setup {
        Setup { ufrag: ufrag.into(), pwd: format!("{ufrag}{ufrag}{ufrag}{ufrag}{ufrag}{ufrag}"), cert: Arc::new(Certificate::generate(1_798_675_200, 30).unwrap()), controlling, hosts: true, servers: 0 }
    }

    fn events(p: &mut Peer) -> Vec<Value> {
        let said = std::mem::take(&mut p.said);
        let (text, bytes): (Vec<Said>, Vec<Said>) = said.into_iter().partition(|s| matches!(s, Said::Text(_)));
        p.said = bytes;
        text.into_iter().map(|s| if let Said::Text(t) = s { serde_json::from_str(&t).unwrap() } else { Value::Null }).collect()
    }

    fn carry(a: &mut Peer, at_a: SocketAddr, b: &mut Peer, at_b: SocketAddr, now: &mut Instant, rounds: usize) {
        for _ in 0..rounds {
            a.tick(*now);
            b.tick(*now);
            for (to, bytes) in std::mem::take(&mut a.out) {
                if to == at_b {
                    b.packet(at_a, &bytes, *now);
                }
            }
            for (to, bytes) in std::mem::take(&mut b.out) {
                if to == at_a {
                    a.packet(at_b, &bytes, *now);
                }
            }
            *now += Duration::from_millis(10);
        }
    }

    #[test]
    fn two_peers_connect_and_their_channels_carry_messages() {
        let (at_a, at_b): (SocketAddr, SocketAddr) = ("10.0.0.1:5001".parse().unwrap(), "10.0.0.2:5002".parse().unwrap());
        let (mut a, mut b) = (Peer::new(setup("aaaa", true), Some(at_a)), Peer::new(setup("bbbb", false), Some(at_b)));
        let mut now = Instant::now();
        a.start(now);
        b.start(now);
        // Each tells the page of its address under a name, and that this is all.
        let from_a = events(&mut a);
        let candidate = from_a[0]["c"].as_str().unwrap().to_string();
        assert!(candidate.contains(".local 5001 typ host") && !candidate.contains("10.0.0.1"), "{candidate}");
        assert_eq!(from_a[1]["e"], "gathered");
        let from_b = events(&mut b);
        let print = |p: &Peer| json!([["sha-256", p.setup.cert.fingerprint()]]);
        // The channel is asked for before there is any connection.
        a.order(&json!({ "op": "channel", "sid": 0, "label": "chat", "protocol": "p", "unordered": false }).to_string(), now);
        a.order(&json!({ "op": "channel", "sid": 4, "label": "agreed", "negotiated": true, "unordered": true, "retransmits": 0 }).to_string(), now);
        b.order(&json!({ "op": "channel", "sid": 4, "label": "agreed", "negotiated": true, "unordered": true, "retransmits": 0 }).to_string(), now);
        a.order(&json!({ "op": "remote", "ufrag": "bbbb", "pwd": "bbbbbbbbbbbbbbbbbbbbbbbb", "fingerprints": print(&b), "client": false, "port": 5000 }).to_string(), now);
        b.order(&json!({ "op": "remote", "ufrag": "aaaa", "pwd": "aaaaaaaaaaaaaaaaaaaaaaaa", "fingerprints": print(&a), "client": true, "port": 5000 }).to_string(), now);
        // The names are known in this process, so the candidates lead somewhere.
        a.order(&json!({ "op": "candidate", "c": from_b[0]["c"] }).to_string(), now);
        b.order(&json!({ "op": "candidate", "c": candidate }).to_string(), now);
        carry(&mut a, at_a, &mut b, at_b, &mut now, 60);
        let (ea, eb) = (events(&mut a), events(&mut b));
        let has = |e: &[Value], kind: &str, key: &str, value: &str| e.iter().any(|v| v["e"] == kind && v[key] == value);
        assert!((has(&ea, "ice", "state", "connected") || has(&ea, "ice", "state", "completed")) && has(&ea, "dtls", "state", "connected") && has(&ea, "sctp", "state", "connected"), "{ea:?}");
        assert!(has(&eb, "dtls", "role", "client") && has(&eb, "sctp", "state", "connected"), "{eb:?}");
        assert!(ea.iter().any(|v| v["e"] == "open" && v["sid"] == 0) && ea.iter().any(|v| v["e"] == "open" && v["sid"] == 4), "{ea:?}");
        let told = eb.iter().find(|v| v["e"] == "channel").unwrap();
        assert_eq!((told["sid"].as_u64(), told["label"].as_str(), told["protocol"].as_str(), told["unordered"].as_bool()), (Some(0), Some("chat"), Some("p"), Some(false)));
        // Text, bytes, nothing at all, and something large, both ways.
        let big: Vec<u8> = (0..100_000u32).map(|i| (i * 7) as u8).collect();
        a.message(&[&[0, 0, 0][..], "gr\u{fc}\u{df}e".as_bytes()].concat(), now);
        a.message(&[0, 0, 0], now);
        a.message(&[0, 0, 1], now);
        b.message(&[&[0, 0, 1][..], &big].concat(), now);
        b.message(&[0, 4, 1, 9, 9], now);
        carry(&mut a, at_a, &mut b, at_b, &mut now, 200);
        let bytes = |p: &mut Peer| std::mem::take(&mut p.said).into_iter().filter_map(|s| if let Said::Bytes(b) = s { Some(b) } else { None }).collect::<Vec<_>>();
        let (ea, eb) = (events(&mut a), events(&mut b));
        assert_eq!(bytes(&mut b), vec![[&[0, 0, 0][..], "gr\u{fc}\u{df}e".as_bytes()].concat(), vec![0, 0, 0], vec![0, 0, 1]]);
        let got = bytes(&mut a);
        assert!(got.contains(&[&[0, 0, 1][..], &big].concat()) && got.contains(&vec![0, 4, 1, 9, 9]) && got.len() == 2);
        // The page is told how much of what it queued has gone, and of nothing it did not queue.
        let gone = |e: &[Value], sid: u64| e.iter().filter(|v| v["e"] == "sent" && v["sid"] == sid).map(|v| v["bytes"].as_u64().unwrap()).sum::<u64>();
        assert_eq!((gone(&ea, 0), gone(&eb, 0), gone(&eb, 4)), (7, 100_000, 2), "{ea:?}");
        // One side closes a channel: both hear that it is closed, and the stream can be used again.
        a.order(&json!({ "op": "close", "sid": 0 }).to_string(), now);
        carry(&mut a, at_a, &mut b, at_b, &mut now, 100);
        let (ea, eb) = (events(&mut a), events(&mut b));
        assert!(ea.iter().any(|v| v["e"] == "closed" && v["sid"] == 0), "{ea:?}");
        assert!(eb.iter().any(|v| v["e"] == "closing" && v["sid"] == 0) && eb.iter().any(|v| v["e"] == "closed" && v["sid"] == 0), "{eb:?}");
        b.order(&json!({ "op": "channel", "sid": 0, "label": "again" }).to_string(), now);
        carry(&mut a, at_a, &mut b, at_b, &mut now, 100);
        assert!(events(&mut a).iter().any(|v| v["e"] == "channel" && v["label"] == "again"));
        // And when one stops, the other hears of it.
        a.order(&json!({ "op": "stop" }).to_string(), now);
        assert!(a.stopped);
        carry(&mut a, at_a, &mut b, at_b, &mut now, 20);
        let eb = events(&mut b);
        assert!(has(&eb, "dtls", "state", "closed") && has(&eb, "sctp", "state", "closed"), "{eb:?}");
    }

    /// Two peers that are connected, and the time.
    fn joined() -> (Peer, Peer, Instant) {
        let (at_a, at_b): (SocketAddr, SocketAddr) = ("10.0.0.1:5001".parse().unwrap(), "10.0.0.2:5002".parse().unwrap());
        let (mut a, mut b) = (Peer::new(setup("aaaa", true), Some(at_a)), Peer::new(setup("bbbb", false), Some(at_b)));
        let mut now = Instant::now();
        let print = |p: &Peer| json!([["sha-256", p.setup.cert.fingerprint()]]);
        let (pa, pb) = (print(&a), print(&b));
        a.order(&json!({ "op": "remote", "ufrag": "bbbb", "pwd": "bbbbbbbbbbbbbbbbbbbbbbbb", "fingerprints": pb, "client": false }).to_string(), now);
        b.order(&json!({ "op": "remote", "ufrag": "aaaa", "pwd": "aaaaaaaaaaaaaaaaaaaaaaaa", "fingerprints": pa, "client": true }).to_string(), now);
        a.order(&json!({ "op": "candidate", "c": "candidate:1 1 udp 1 10.0.0.2 5002 typ host" }).to_string(), now);
        carry(&mut a, at_a, &mut b, at_b, &mut now, 60);
        assert!(a.sctp_up && b.sctp_up);
        events(&mut a);
        events(&mut b);
        (a, b, now)
    }

    #[test]
    fn what_the_other_side_opens_and_says_has_bounds() {
        let (mut a, _, now) = joined();
        let open = |label: usize| dcep::Open { unordered: false, retransmits: None, lifetime: None, priority: 0, label: "x".repeat(label), protocol: String::new() }.write();
        // Names that take more than their share, then channels without end: the rest are refused.
        for sid in 0..40 {
            a.heard(sid, dcep::CONTROL, open(60_000), now);
        }
        assert_eq!(a.channels.len(), MOST_NAMES / 60_000);
        a.channels.clear();
        for sid in 0..5000 {
            a.heard(sid, dcep::CONTROL, open(1), now);
        }
        assert_eq!(a.channels.len(), MOST_CHANNELS);
        // A message on a channel that is not there, and of a kind nobody knows, go nowhere.
        a.said.clear();
        a.heard(6000, dcep::TEXT, vec![1], now);
        a.heard(1, 9999, vec![1], now);
        assert!(a.said.is_empty());
        // One that overtook the answer to our own opening says that the channel is there.
        a.order(&json!({ "op": "channel", "sid": 9001, "label": "ours", "unordered": true }).to_string(), now);
        a.heard(9001, dcep::TEXT, b"early".to_vec(), now);
        assert!(events(&mut a).iter().any(|e| e["e"] == "open" && e["sid"] == 9001) && matches!(&a.said[..], [Said::Bytes(b)] if b[3..] == *b"early"));
    }

    #[test]
    fn damaged_datagrams_never_panic_and_never_speak_for_the_other_side() {
        let (at_a, at_b): (SocketAddr, SocketAddr) = ("10.0.0.1:5001".parse().unwrap(), "10.0.0.2:5002".parse().unwrap());
        let mut seed = 5u64;
        let mut roll = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        let (mut a, mut b) = (Peer::new(setup("aaaa", true), Some(at_a)), Peer::new(setup("bbbb", false), Some(at_b)));
        let mut now = Instant::now();
        let print = |p: &Peer| json!([["sha-256", p.setup.cert.fingerprint()]]);
        let (pa, pb) = (print(&a), print(&b));
        a.order(&json!({ "op": "channel", "sid": 1, "label": "chat" }).to_string(), now);
        a.order(&json!({ "op": "remote", "ufrag": "bbbb", "pwd": "bbbbbbbbbbbbbbbbbbbbbbbb", "fingerprints": pb, "client": false }).to_string(), now);
        b.order(&json!({ "op": "remote", "ufrag": "aaaa", "pwd": "aaaaaaaaaaaaaaaaaaaaaaaa", "fingerprints": pa, "client": true }).to_string(), now);
        a.order(&json!({ "op": "candidate", "c": "candidate:1 1 udp 1 10.0.0.2 5002 typ host" }).to_string(), now);
        for round in 0..400 {
            a.tick(now);
            b.tick(now);
            if a.sctp_up && round % 10 == 0 {
                a.message(&[&[0, 1, 0][..], b"true words"].concat(), now);
            }
            let out: Vec<_> = std::mem::take(&mut a.out).into_iter().map(|o| (true, o.1)).chain(std::mem::take(&mut b.out).into_iter().map(|o| (false, o.1))).collect();
            for (from_a, bytes) in out {
                let (to, from) = if from_a { (&mut b, at_a) } else { (&mut a, at_b) };
                // Behind each true datagram comes a damaged one; of a handshake record only the
                // head is left alone, since who changes one in the clear can end the handshake.
                to.packet(from, &bytes, now);
                let mut bad = bytes.clone();
                let sealed = to.sctp_up && !stun::looks_like(&bytes);
                if stun::looks_like(&bytes) || sealed {
                    match roll() % 3 {
                        0 => bad.truncate(roll() % bytes.len()),
                        1 => bad.extend_from_within(..),
                        _ => bad[roll() % bytes.len()] ^= 1 + (roll() % 255) as u8,
                    }
                    to.packet(from, &bad, now);
                }
                // And something made up altogether.
                let made_up: Vec<u8> = (0..roll() % 200).map(|i| if i == 0 { [0, 1, 20, 21, 23, 63, 64][roll() % 7] } else { roll() as u8 }).collect();
                to.packet(from, &made_up, now);
            }
            now += Duration::from_millis(20);
        }
        assert!(a.sctp_up && b.sctp_up);
        let said: Vec<&Vec<u8>> = b.said.iter().filter_map(|s| if let Said::Bytes(b) = s { Some(b) } else { None }).collect();
        assert!(said.len() > 20 && said.iter().all(|m| m[3..] == *b"true words"));
    }

    #[test]
    fn only_names_that_browsers_make_up_are_looked_up() {
        let mut a = Peer::new(setup("aaaa", true), Some("10.0.0.1:5001".parse().unwrap()));
        let now = Instant::now();
        for name in ["printer.local", "example.org", "0f0e0d0c-0b0a-4908-8706-050403020100.example.org", "0f0e0d0c-0b0a-4908-8706-05040302010g.local", ".local"] {
            a.order(&json!({ "op": "candidate", "c": format!("candidate:1 1 udp 7 {name} 5002 typ host") }).to_string(), now);
        }
        assert!(a.strangers.is_empty());
        for _ in 0..20 {
            a.order(&json!({ "op": "candidate", "c": "candidate:1 1 udp 7 0f0e0d0c-0b0a-4908-8706-050403020100.local 5002 typ host" }).to_string(), now);
        }
        assert_eq!(a.strangers.len(), MOST_STRANGERS);
        assert_eq!(a.strangers[0], ("0f0e0d0c-0b0a-4908-8706-050403020100.local".to_string(), 5002, 7));
    }

    #[test]
    fn nothing_of_the_application_goes_out_without_consent() {
        let (at_a, at_b): (SocketAddr, SocketAddr) = ("10.0.0.1:5001".parse().unwrap(), "10.0.0.2:5002".parse().unwrap());
        let mut a = Peer::new(setup("aaaa", true), Some(at_a));
        let now = Instant::now();
        a.start(now);
        let print = json!([["sha-256", a.setup.cert.fingerprint()]]);
        a.order(&json!({ "op": "remote", "ufrag": "bbbb", "pwd": "bbbbbbbbbbbbbbbbbbbbbbbb", "fingerprints": print, "client": true, "port": 5000 }).to_string(), now);
        a.order(&json!({ "op": "candidate", "c": "candidate:1 1 udp 2130706431 10.0.0.2 5002 typ host" }).to_string(), now);
        for port in [22, 5060, 10080] {
            a.order(&json!({ "op": "candidate", "c": format!("candidate:1 1 udp 2130706431 10.0.0.2 {port} typ host") }).to_string(), now);
        }
        a.order(&json!({ "op": "candidate", "c": "candidate:1 1 udp 2130706431 nobody.local 5002 typ host" }).to_string(), now);
        a.order(&json!({ "op": "candidate", "c": "candidate:1 1 tcp 2130706431 10.0.0.3 5002 typ host tcptype passive" }).to_string(), now);
        let mut t = now;
        for _ in 0..200 {
            a.tick(t);
            // Something that looks like a handshake comes from where the checks go: it is not heard.
            a.packet(at_b, &[22, 0xfe, 0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1], t);
            t += Duration::from_millis(50);
        }
        // Only checks went out, only to the one place that may be asked, and each is a STUN message.
        assert!(!a.out.is_empty());
        assert!(a.out.iter().all(|(to, bytes)| *to == at_b && stun::looks_like(bytes)));
        assert!(a.dtls.is_none());
        // Orders that make no sense are not followed.
        a.order("not json", t);
        a.order("{\"op\":\"channel\",\"sid\":\"x\"}", t);
        a.order("{\"op\":\"close\",\"sid\":99}", t);
        a.message(&[0], t);
        a.message(&[9, 9, 0, 1], t);
        assert!(a.channels.is_empty());
    }
}
