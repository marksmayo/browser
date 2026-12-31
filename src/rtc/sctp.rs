//! SCTP (RFC 9260) as data channels use it: carried in DTLS (RFC 8261), one association with many
//! streams (RFC 8831). Messages are cut into pieces and put together again, in order or not, sent
//! again when lost or given up after a while (RFC 3758), and streams are reset to close channels
//! (RFC 6525).
//!
//! There is no I/O here: packets come in through `handle`, those to send are left in `out`, and
//! what happened is left in `events`. Packets come from the other side of a DTLS connection, which
//! is whoever the page chose to talk to: nothing here trusts a length or a number in them.

use ring::hmac;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, Instant};

const DATA: u8 = 0;
const INIT: u8 = 1;
const INIT_ACK: u8 = 2;
const SACK: u8 = 3;
const HEARTBEAT: u8 = 4;
const HEARTBEAT_ACK: u8 = 5;
const ABORT: u8 = 6;
const SHUTDOWN: u8 = 7;
const SHUTDOWN_ACK: u8 = 8;
const COOKIE_ECHO: u8 = 10;
const COOKIE_ACK: u8 = 11;
const SHUTDOWN_COMPLETE: u8 = 14;
const RECONFIG: u8 = 130;
const FORWARD_TSN: u8 = 192;

/// The largest packet made, so that with DTLS and UDP around it, it fits where anything fits.
const PACKET: usize = 1180;
const PIECE: usize = PACKET - 12 - 16;
/// How much is held for the application before the other side is told to wait, and how far ahead
/// of what has arrived in order a piece may be.
const ROOM: usize = 1 << 20;
const AHEAD: usize = 8192;
/// How much the application may have waiting to go out.
pub const BACKLOG: usize = 32 << 20;
const STREAMS: u16 = 65535;
/// The cause of an ABORT that says the application wanted it (RFC 9260, 3.3.10.12).
const USER_ABORT: u16 = 12;
const RTO_FIRST: Duration = Duration::from_millis(600);
const RTO_LEAST: Duration = Duration::from_millis(200);
const RTO_MOST: Duration = Duration::from_secs(8);
const HEARTBEAT_EVERY: Duration = Duration::from_secs(30);
const GIVE_UP: u32 = 10;

/// The checksum of SCTP packets: CRC-32C (RFC 9260, appendix A).
pub fn crc32c(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82F6_3B78 & (!(crc & 1)).wrapping_add(1));
        }
    }
    !crc
}

/// Is `a` after `b`, as numbers that wrap around go?
fn after(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    New,
    CookieWait,
    CookieEchoed,
    Established,
    ShutdownSent,
    ShutdownAckSent,
    Closed,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Connected,
    Message { stream: u16, ppid: u32, data: Vec<u8> },
    /// The other side has reset what it sends on these streams.
    Reset(Vec<u16>),
    /// What we send on these streams has been reset, as asked.
    ResetDone(Vec<u16>),
    /// This much of what the application queued on a stream has gone out for the first time.
    Sent { stream: u16, bytes: usize },
    /// It is over; with an error or not, and the reason the other side gave for ending it at once.
    Closed(bool, Option<u16>),
}

/// How hard to try (RFC 3758): forever, a number of times again, or for some time.
#[derive(Clone, Copy, Default, Debug)]
pub struct Effort {
    pub unordered: bool,
    pub retransmits: Option<u16>,
    pub lifetime: Option<Duration>,
}

struct Outgoing {
    id: u64,
    stream: u16,
    ppid: u32,
    data: Vec<u8>,
    at: usize,
    ssn: Option<u16>,
    effort: Effort,
    until: Option<Instant>,
}

struct Chunk {
    tsn: u32,
    stream: u16,
    ssn: u16,
    ppid: u32,
    flags: u8,
    data: Vec<u8>,
    sent: Instant,
    times: u32,
    acked: bool,
    again: bool,
    missed: u8,
    abandoned: bool,
    message: u64,
    retransmits: Option<u16>,
    until: Option<Instant>,
}

struct Piece {
    flags: u8,
    ssn: u16,
    ppid: u32,
    data: Vec<u8>,
}

/// What keeping a piece of so many bytes costs, so that a great many tiny ones are not free.
fn cost(bytes: usize) -> usize {
    bytes + 512
}

#[derive(Default)]
struct Inbound {
    next_ssn: u16,
    pieces: BTreeMap<u64, Piece>,
    /// Whole messages in order that wait for an earlier one: by number, where they start and end.
    ready: BTreeMap<u16, (u64, u64)>,
}

pub struct Association {
    state: State,
    local_port: u16,
    remote_port: u16,
    my_tag: u32,
    peer_tag: u32,
    secret: [u8; 32],
    /// The largest message taken from the other side.
    max_message: usize,
    // Sending.
    next_tsn: u32,
    queue: VecDeque<Outgoing>,
    queued: usize,
    sent: VecDeque<Chunk>,
    flight: usize,
    cwnd: usize,
    ssthresh: usize,
    grown: usize,
    peer_room: usize,
    recovering: Option<u32>,
    out_ssn: HashMap<u16, u16>,
    srtt: Option<f64>,
    rttvar: f64,
    rto: Duration,
    t3: Option<Instant>,
    t1: Option<Instant>,
    tries: u32,
    cookie: Vec<u8>,
    /// What the answer to our hello said of the other side.
    cookie_peer: Option<Peer>,
    peer_gives_up: bool,
    peer_resets: bool,
    forward: bool,
    messages: u64,
    // Receiving.
    cum: u64,
    seen: VecDeque<bool>,
    dups: Vec<u32>,
    sack: bool,
    streams: HashMap<u16, Inbound>,
    held: usize,
    /// Handed over, but not read by the page yet: the other side is slowed down by this too.
    unread: usize,
    // Resets.
    my_request: u32,
    peer_request: u32,
    last_result: u32,
    reset_wanted: Vec<u16>,
    reset_asked: Option<(Vec<u16>, u32, Instant)>,
    heard: Instant,
    control: Vec<Vec<u8>>,
    pub out: Vec<Vec<u8>>,
    pub events: VecDeque<Event>,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
    b
}

fn chunk(kind: u8, flags: u8, body: &[u8]) -> Vec<u8> {
    let mut c = vec![kind, flags];
    c.extend_from_slice(&((body.len() + 4) as u16).to_be_bytes());
    c.extend_from_slice(body);
    c.resize(c.len().div_ceil(4) * 4, 0);
    c
}

fn param(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut p = kind.to_be_bytes().to_vec();
    p.extend_from_slice(&((body.len() + 4) as u16).to_be_bytes());
    p.extend_from_slice(body);
    p.resize(p.len().div_ceil(4) * 4, 0);
    p
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]))
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|v| u16::from_be_bytes([v[0], v[1]]))
}

/// The pieces (chunks or parameters) in a run of bytes: each its kind, its flags, what is in it.
/// Ends at the first one whose length cannot be.
fn pieces(mut bytes: &[u8], wide: bool) -> Vec<(u16, u8, &[u8])> {
    let mut out = Vec::new();
    while bytes.len() >= 4 && out.len() < 512 {
        let len = u16::from_be_bytes([bytes[2], bytes[3]]) as usize;
        let Some(body) = bytes.get(4..len).filter(|_| len >= 4) else { break };
        out.push(if wide { (u16::from_be_bytes([bytes[0], bytes[1]]), 0, body) } else { (bytes[0] as u16, bytes[1], body) });
        bytes = bytes.get(len.div_ceil(4) * 4..).unwrap_or(&[]);
    }
    out
}

impl Association {
    pub fn new(local_port: u16, remote_port: u16, max_message: usize, now: Instant) -> Association {
        let my_tag = u32::from_be_bytes(random()).max(1);
        let first = u32::from_be_bytes(random());
        Association {
            state: State::New,
            local_port,
            remote_port,
            my_tag,
            peer_tag: 0,
            secret: random(),
            max_message,
            next_tsn: first,
            queue: VecDeque::new(),
            queued: 0,
            sent: VecDeque::new(),
            flight: 0,
            cwnd: 10 * PACKET,
            ssthresh: usize::MAX / 2,
            grown: 0,
            peer_room: 0,
            recovering: None,
            out_ssn: HashMap::new(),
            srtt: None,
            rttvar: 0.0,
            rto: RTO_FIRST,
            t3: None,
            t1: None,
            tries: 0,
            cookie: Vec::new(),
            cookie_peer: None,
            peer_gives_up: false,
            peer_resets: false,
            forward: false,
            messages: 0,
            cum: 0,
            seen: VecDeque::new(),
            dups: Vec::new(),
            sack: false,
            streams: HashMap::new(),
            held: 0,
            unread: 0,
            my_request: first,
            peer_request: 0,
            last_result: 0,
            reset_wanted: Vec::new(),
            reset_asked: None,
            heard: now,
            control: Vec::new(),
            out: Vec::new(),
            events: VecDeque::new(),
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Bytes the application has handed over that have not gone out yet.
    pub fn queued(&self) -> usize {
        self.queued
    }

    /// Is anything on a stream still to go out?
    pub fn waiting(&self, stream: u16) -> bool {
        self.queue.iter().any(|m| m.stream == stream)
    }

    fn packet(&self, tag: u32, chunks: &[u8]) -> Vec<u8> {
        let mut p = Vec::with_capacity(12 + chunks.len());
        p.extend_from_slice(&self.local_port.to_be_bytes());
        p.extend_from_slice(&self.remote_port.to_be_bytes());
        p.extend_from_slice(&tag.to_be_bytes());
        p.extend_from_slice(&[0; 4]);
        p.extend_from_slice(chunks);
        let sum = crc32c(&p).to_le_bytes();
        p[8..12].copy_from_slice(&sum);
        p
    }

    fn init_body(&self) -> Vec<u8> {
        let mut b = self.my_tag.to_be_bytes().to_vec();
        b.extend_from_slice(&(ROOM as u32).to_be_bytes());
        b.extend_from_slice(&STREAMS.to_be_bytes());
        b.extend_from_slice(&STREAMS.to_be_bytes());
        b.extend_from_slice(&self.my_request.to_be_bytes());
        // What we can do beyond the base: give up on messages, and reset streams.
        b.extend_from_slice(&param(0xC000, &[]));
        b.extend_from_slice(&param(0x8008, &[RECONFIG, FORWARD_TSN]));
        b
    }

    /// Begin: say hello. Both sides may, at once.
    pub fn start(&mut self, now: Instant) {
        if self.state != State::New {
            return;
        }
        self.state = State::CookieWait;
        let p = self.packet(0, &chunk(INIT, 0, &self.init_body()));
        self.out.push(p);
        self.t1 = Some(now + self.rto);
    }

    fn over(&mut self, error: bool, cause: Option<u16>) {
        if self.state != State::Closed {
            self.state = State::Closed;
            self.events.push_back(Event::Closed(error, cause));
        }
        self.queue.clear();
        self.sent.clear();
        self.streams.clear();
        self.seen.clear();
        (self.queued, self.flight, self.held) = (0, 0, 0);
        (self.t1, self.t3, self.reset_asked) = (None, None, None);
        self.control.clear();
    }

    /// End it at once, telling the other side.
    pub fn close(&mut self) {
        if !matches!(self.state, State::New | State::Closed) && self.peer_tag != 0 {
            let p = self.packet(self.peer_tag, &chunk(ABORT, 0, &param(USER_ABORT, &[])));
            self.out.push(p);
        }
        self.over(false, None);
    }

    /// End it once everything sent has arrived.
    pub fn shutdown(&mut self, now: Instant) {
        if self.state == State::Established {
            self.state = State::ShutdownSent;
            self.flush(now);
        }
    }

    /// Queue a message. False if it cannot be taken.
    pub fn send(&mut self, stream: u16, ppid: u32, data: Vec<u8>, effort: Effort, now: Instant) -> bool {
        if self.state != State::Established || self.queued + data.len() > BACKLOG || self.reset_wanted.contains(&stream) || self.reset_asked.as_ref().is_some_and(|r| r.0.contains(&stream)) {
            return false;
        }
        self.messages += 1;
        self.queued += data.len();
        self.queue.push_back(Outgoing { id: self.messages, stream, ppid, data, at: 0, ssn: None, effort, until: effort.lifetime.map(|d| now + d) });
        self.flush(now);
        true
    }

    /// Reset what we send on a stream, once what was sent on it has arrived: this closes a channel.
    pub fn reset(&mut self, stream: u16, now: Instant) {
        if self.state == State::Established && !self.reset_wanted.contains(&stream) {
            self.reset_wanted.push(stream);
            self.flush(now);
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        if self.state == State::Closed || self.state == State::New {
            return None;
        }
        let reset = self.reset_asked.as_ref().map(|r| r.2);
        let life = self.queue.front().and_then(|m| m.until);
        [self.t1, self.t3, reset, life, Some(self.heard + HEARTBEAT_EVERY)].into_iter().flatten().min()
    }

    pub fn tick(&mut self, now: Instant) {
        match self.state {
            State::New | State::Closed => return,
            State::CookieWait | State::CookieEchoed | State::ShutdownSent | State::ShutdownAckSent if self.t1.is_some_and(|t| t <= now) => {
                self.tries += 1;
                if self.tries > GIVE_UP {
                    return self.over(true, None);
                }
                self.rto = (self.rto * 2).min(RTO_MOST);
                self.t1 = Some(now + self.rto);
                let p = match self.state {
                    State::CookieWait => self.packet(0, &chunk(INIT, 0, &self.init_body())),
                    State::CookieEchoed => self.packet(self.peer_tag, &chunk(COOKIE_ECHO, 0, &self.cookie)),
                    State::ShutdownSent if self.sent.is_empty() && self.queue.is_empty() => self.packet(self.peer_tag, &chunk(SHUTDOWN, 0, &(self.cum as u32).to_be_bytes())),
                    State::ShutdownAckSent => self.packet(self.peer_tag, &chunk(SHUTDOWN_ACK, 0, &[])),
                    _ => Vec::new(),
                };
                if !p.is_empty() {
                    self.out.push(p);
                }
            }
            _ => {}
        }
        if self.t3.is_some_and(|t| t <= now) {
            // Nothing came back in time: slow right down, and send again what is out.
            self.tries += 1;
            if self.tries > GIVE_UP {
                return self.over(true, None);
            }
            self.ssthresh = (self.cwnd / 2).max(4 * PACKET);
            self.cwnd = PACKET;
            self.grown = 0;
            self.recovering = None;
            self.rto = (self.rto * 2).min(RTO_MOST);
            self.t3 = None;
            for i in 0..self.sent.len() {
                if !self.sent[i].acked && !self.sent[i].abandoned {
                    self.lost(i, now);
                }
            }
            self.forward |= self.sent.front().is_some_and(|c| c.abandoned);
        }
        if let Some((streams, last, at)) = &mut self.reset_asked {
            if *at <= now {
                *at = now + self.rto;
                let mut body = self.my_request.to_be_bytes().to_vec();
                body.extend_from_slice(&self.peer_request.wrapping_sub(1).to_be_bytes());
                body.extend_from_slice(&last.to_be_bytes());
                streams.iter().for_each(|s| body.extend_from_slice(&s.to_be_bytes()));
                self.control.push(chunk(RECONFIG, 0, &param(13, &body)));
            }
        }
        if self.state == State::Established && now.saturating_duration_since(self.heard) >= HEARTBEAT_EVERY {
            self.heard = now;
            self.control.push(chunk(HEARTBEAT, 0, &param(1, &random::<8>())));
        }
        self.flush(now);
    }

    /// A piece is taken for lost: it goes again, unless its message is one to give up on.
    fn lost(&mut self, i: usize, now: Instant) {
        let c = &self.sent[i];
        if c.again || c.acked || c.abandoned {
            return;
        }
        let over = c.retransmits.is_some_and(|n| c.times > n as u32) || c.until.is_some_and(|t| t <= now);
        if !(over && self.peer_gives_up) {
            self.flight = self.flight.saturating_sub(c.data.len());
            self.sent[i].again = true;
            return;
        }
        let message = c.message;
        for c in self.sent.iter_mut().filter(|c| c.message == message && !c.acked && !c.abandoned) {
            if !c.again {
                self.flight = self.flight.saturating_sub(c.data.len());
            }
            c.abandoned = true;
            c.again = false;
        }
        // What is left of it is not sent at all.
        if let Some(at) = self.queue.iter().position(|m| m.id == message) {
            let m = self.queue.remove(at).unwrap();
            let rest = m.data.len() - m.at;
            self.queued -= rest;
            self.events.push_back(Event::Sent { stream: m.stream, bytes: rest });
        }
    }

    /// Put into packets what there is to send, as far as the other side and the path can take it.
    fn flush(&mut self, now: Instant) {
        if !matches!(self.state, State::Established | State::ShutdownSent | State::ShutdownAckSent) {
            return;
        }
        let mut chunks: Vec<Vec<u8>> = std::mem::take(&mut self.control);
        if self.sack {
            self.sack = false;
            let room = ROOM.saturating_sub(self.held + self.unread) as u32;
            let mut body = (self.cum as u32).to_be_bytes().to_vec();
            body.extend_from_slice(&room.to_be_bytes());
            let mut gaps = Vec::new();
            let mut i = 0;
            while i < self.seen.len() && gaps.len() < 64 {
                if self.seen[i] {
                    let from = i;
                    while i + 1 < self.seen.len() && self.seen[i + 1] {
                        i += 1;
                    }
                    if i + 1 <= u16::MAX as usize {
                        gaps.push((from as u16 + 1, i as u16 + 1));
                    }
                }
                i += 1;
            }
            self.dups.truncate(16);
            body.extend_from_slice(&(gaps.len() as u16).to_be_bytes());
            body.extend_from_slice(&(self.dups.len() as u16).to_be_bytes());
            gaps.iter().for_each(|g| body.extend_from_slice(&[g.0.to_be_bytes(), g.1.to_be_bytes()].concat()));
            self.dups.drain(..).for_each(|d| body.extend_from_slice(&d.to_be_bytes()));
            chunks.push(chunk(SACK, 0, &body));
        }
        if self.forward {
            self.forward = false;
            // Past every piece given up at the front of what is out.
            let mut body = Vec::new();
            let mut upto = None;
            let mut orders: Vec<(u16, u16)> = Vec::new();
            for c in self.sent.iter().take_while(|c| c.abandoned || c.acked) {
                upto = Some(c.tsn);
                if c.abandoned && c.flags & 4 == 0 {
                    orders.retain(|o| o.0 != c.stream);
                    orders.push((c.stream, c.ssn));
                }
            }
            if let Some(upto) = upto {
                body.extend_from_slice(&upto.to_be_bytes());
                orders.iter().take(256).for_each(|o| body.extend_from_slice(&[o.0.to_be_bytes(), o.1.to_be_bytes()].concat()));
                chunks.push(chunk(FORWARD_TSN, 0, &body));
                self.t3.get_or_insert(now + self.rto);
            }
        }
        // What was lost goes first; one packet's worth of it goes whatever the window says.
        let mut again = 0;
        for c in self.sent.iter_mut().filter(|c| c.again && !c.acked && !c.abandoned) {
            if again > 0 && self.flight + c.data.len() > self.cwnd {
                break;
            }
            again += c.data.len();
            c.again = false;
            c.times += 1;
            c.sent = now;
            c.missed = 0;
            self.flight += c.data.len();
            chunks.push(data_chunk(c));
        }
        // Then what is new, while there is room for it on the way and at the other end.
        while self.state == State::Established && !self.queue.is_empty() {
            let m = &self.queue[0];
            if m.at == 0 && m.until.is_some_and(|t| t <= now) && self.peer_gives_up {
                // Too late before any of it went out.
                let m = self.queue.pop_front().unwrap();
                self.queued -= m.data.len();
                self.events.push_back(Event::Sent { stream: m.stream, bytes: m.data.len() });
                continue;
            }
            let n = (m.data.len() - m.at).min(PIECE);
            let room = self.peer_room.saturating_sub(self.flight);
            if self.flight + n > self.cwnd && self.flight > 0 || (n > room && self.flight > 0) {
                break;
            }
            let m = &mut self.queue[0];
            let ordered = !m.effort.unordered;
            let ssn = *m.ssn.get_or_insert_with(|| if ordered { *self.out_ssn.entry(m.stream).or_insert(0) } else { 0 });
            let (first, last) = (m.at == 0, m.at + n == m.data.len());
            let c = Chunk { tsn: self.next_tsn, stream: m.stream, ssn, ppid: m.ppid, flags: (first as u8) << 1 | last as u8 | (!ordered as u8) << 2, data: m.data[m.at..m.at + n].to_vec(), sent: now, times: 1, acked: false, again: false, missed: 0, abandoned: false, message: m.id, retransmits: m.effort.retransmits, until: m.until };
            m.at += n;
            self.next_tsn = self.next_tsn.wrapping_add(1);
            self.flight += n;
            self.queued -= n;
            match self.events.back_mut() {
                Some(Event::Sent { stream, bytes }) if *stream == c.stream => *bytes += n,
                _ => self.events.push_back(Event::Sent { stream: c.stream, bytes: n }),
            }
            chunks.push(data_chunk(&c));
            self.sent.push_back(c);
            if last {
                let m = self.queue.pop_front().unwrap();
                if ordered {
                    *self.out_ssn.entry(m.stream).or_insert(0) = ssn.wrapping_add(1);
                }
            }
        }
        if !self.sent.is_empty() {
            self.t3.get_or_insert(now + self.rto);
        }
        // A stream is reset when nothing of it is left to send or to hear of.
        if self.reset_asked.is_none() && !self.reset_wanted.is_empty() && self.peer_resets {
            let busy = |s: &u16| self.queue.iter().any(|m| m.stream == *s) || self.sent.iter().any(|c| c.stream == *s && !c.acked && !c.abandoned);
            let (ready, wait): (Vec<u16>, Vec<u16>) = self.reset_wanted.iter().copied().partition(|s| !busy(s));
            if !ready.is_empty() {
                self.reset_wanted = wait;
                self.reset_asked = Some((ready, self.next_tsn.wrapping_sub(1), now));
                let (streams, last, _) = self.reset_asked.as_ref().unwrap();
                let mut body = self.my_request.to_be_bytes().to_vec();
                body.extend_from_slice(&self.peer_request.wrapping_sub(1).to_be_bytes());
                body.extend_from_slice(&last.to_be_bytes());
                streams.iter().for_each(|s| body.extend_from_slice(&s.to_be_bytes()));
                chunks.push(chunk(RECONFIG, 0, &param(13, &body)));
                self.reset_asked.as_mut().unwrap().2 = now + self.rto;
            }
        }
        if self.state == State::ShutdownSent && self.sent.is_empty() && self.queue.is_empty() && self.t1.is_none() {
            chunks.push(chunk(SHUTDOWN, 0, &(self.cum as u32).to_be_bytes()));
            self.t1 = Some(now + self.rto);
        }
        let mut packet = Vec::new();
        for c in chunks {
            if !packet.is_empty() && packet.len() + c.len() > PACKET - 12 {
                let p = self.packet(self.peer_tag, &packet);
                self.out.push(p);
                packet.clear();
            }
            packet.extend_from_slice(&c);
        }
        if !packet.is_empty() {
            let p = self.packet(self.peer_tag, &packet);
            self.out.push(p);
        }
    }

    /// A packet arrived (out of a DTLS record).
    pub fn handle(&mut self, packet: &[u8], now: Instant) {
        if self.state == State::Closed || packet.len() < 16 || packet.len() > 16384 {
            return;
        }
        let mut zeroed = packet.to_vec();
        zeroed[8..12].fill(0);
        if crc32c(&zeroed).to_le_bytes() != packet[8..12] {
            return;
        }
        let tag = be32(packet, 4).unwrap_or(0);
        let chunks = pieces(&packet[12..], false);
        for (n, (kind, flags, body)) in chunks.iter().enumerate() {
            let kind = *kind as u8;
            // A hello comes alone and names nobody; everything else has to name us.
            let named = match kind {
                INIT => tag == 0 && chunks.len() == 1,
                ABORT | SHUTDOWN_COMPLETE if flags & 1 == 1 => tag == self.peer_tag && self.peer_tag != 0,
                _ => tag == self.my_tag,
            };
            if !named {
                return;
            }
            self.heard = now;
            match kind {
                INIT => self.hello(body),
                INIT_ACK if self.state == State::CookieWait => {
                    let Some(peer) = Peer::read(body) else { return };
                    let Some(cookie) = pieces(body.get(16..).unwrap_or(&[]), true).into_iter().find(|p| p.0 == 7).map(|p| p.2.to_vec()) else { return };
                    self.peer_tag = peer.tag;
                    self.cookie_peer = Some(peer);
                    self.cookie = cookie;
                    self.state = State::CookieEchoed;
                    self.tries = 0;
                    self.t1 = Some(now + self.rto);
                    let p = self.packet(self.peer_tag, &chunk(COOKIE_ECHO, 0, &self.cookie));
                    self.out.push(p);
                }
                COOKIE_ECHO => {
                    let Some(peer) = self.cookie_of(body) else { return };
                    match self.state {
                        State::New | State::CookieWait | State::CookieEchoed => self.establish(&peer, now),
                        _ if peer.tag != self.peer_tag => return,
                        _ => {}
                    }
                    self.control.push(chunk(COOKIE_ACK, 0, &[]));
                }
                COOKIE_ACK if self.state == State::CookieEchoed => {
                    // What the other side can do was in its answer to our hello, which the cookie holds.
                    let Some(peer) = self.cookie_peer.take() else { return };
                    self.establish(&peer, now);
                }
                DATA if n < 512 => self.data(*flags, body, now),
                SACK => self.acked(body, now),
                HEARTBEAT => self.control.push(chunk(HEARTBEAT_ACK, 0, body)),
                HEARTBEAT_ACK => {}
                ABORT => return self.over(true, pieces(body, true).first().map(|c| c.0)),
                SHUTDOWN => {
                    if matches!(self.state, State::Established | State::ShutdownSent) {
                        self.acked_upto(be32(body, 0).unwrap_or(self.next_tsn.wrapping_sub(1)), now);
                        self.state = State::ShutdownAckSent;
                        self.queue.clear();
                        self.queued = 0;
                        self.t1 = Some(now + self.rto);
                        self.control.push(chunk(SHUTDOWN_ACK, 0, &[]));
                    }
                }
                SHUTDOWN_ACK => {
                    if matches!(self.state, State::ShutdownSent | State::ShutdownAckSent) {
                        let p = self.packet(self.peer_tag, &chunk(SHUTDOWN_COMPLETE, 0, &[]));
                        self.out.push(p);
                        return self.over(false, None);
                    }
                }
                SHUTDOWN_COMPLETE if self.state == State::ShutdownAckSent => return self.over(false, None),
                RECONFIG => self.reconfigure(body, now),
                FORWARD_TSN => self.forwarded(body),
                // What is not known is skipped, or ends the reading of the packet, as its number says.
                k if k & 0x80 == 0 && !matches!(k, 1..=14) => break,
                _ => {}
            }
            if self.state == State::Closed {
                return;
            }
        }
        self.flush(now);
    }

    /// The other side says hello. It is answered with all that is known of it, signed, and nothing
    /// is kept: who answers with it is who was asked.
    fn hello(&mut self, body: &[u8]) {
        let Some(peer) = Peer::read(body) else { return };
        if matches!(self.state, State::ShutdownSent | State::ShutdownAckSent) {
            return;
        }
        let mut cookie = peer.write();
        cookie.extend_from_slice(&std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()).to_be_bytes());
        let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &self.secret), &cookie);
        cookie.extend_from_slice(tag.as_ref());
        let mut answer = self.init_body();
        answer.extend_from_slice(&param(7, &cookie));
        let p = self.packet(peer.tag, &chunk(INIT_ACK, 0, &answer));
        self.out.push(p);
    }

    fn cookie_of(&self, cookie: &[u8]) -> Option<Peer> {
        let (said, tag) = cookie.split_at_checked(cookie.len().checked_sub(32)?)?;
        hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, &self.secret), said, tag).ok()?;
        let made = u64::from_be_bytes(said.get(14..22)?.try_into().ok()?);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        (now.saturating_sub(made) <= 60).then(|| Peer::unwrite(said)).flatten()
    }

    fn establish(&mut self, peer: &Peer, now: Instant) {
        if matches!(self.state, State::Established) {
            return;
        }
        self.peer_tag = peer.tag;
        self.cum = (1u64 << 32) + peer.first as u64 - 1;
        self.peer_request = peer.first;
        self.peer_room = peer.room as usize;
        self.peer_gives_up = peer.gives_up;
        self.peer_resets = peer.resets;
        self.state = State::Established;
        self.tries = 0;
        self.t1 = None;
        self.rto = RTO_FIRST;
        self.heard = now;
        self.events.push_back(Event::Connected);
    }

    fn data(&mut self, flags: u8, body: &[u8], now: Instant) {
        let (Some(tsn), Some(stream), Some(ssn), Some(ppid), Some(data)) = (be32(body, 0), be16(body, 4), be16(body, 6), be32(body, 8), body.get(12..)) else { return };
        if self.state != State::Established && self.state != State::ShutdownSent || data.is_empty() {
            return;
        }
        self.sack = true;
        let ahead = tsn.wrapping_sub(self.cum as u32);
        if ahead == 0 || ahead > 1 << 31 {
            self.dups.push(tsn);
            return;
        }
        let i = ahead as usize - 1;
        // Too far ahead, or no room for it: as if it never came. The next in order is always taken.
        // Unless the page is far behind with reading: then all has to wait.
        if i >= AHEAD || (i > 0 && self.held + self.unread + cost(data.len()) > ROOM) || self.unread > 2 * ROOM {
            return;
        }
        if self.seen.len() <= i {
            self.seen.resize(i + 1, false);
        }
        if self.seen[i] {
            self.dups.push(tsn);
            return;
        }
        self.seen[i] = true;
        let at = self.cum + ahead as u64;
        while self.seen.front() == Some(&true) {
            self.seen.pop_front();
            self.cum += 1;
        }
        self.held += cost(data.len());
        if self.held > ROOM + self.max_message + PACKET {
            self.close();
            return;
        }
        let s = self.streams.entry(stream).or_default();
        s.pieces.insert(at, Piece { flags, ssn, ppid, data: data.to_vec() });
        // Is the message this piece belongs to whole now?
        let (mut from, mut to) = (at, at);
        while s.pieces[&from].flags & 2 == 0 {
            if from == 0 || !s.pieces.contains_key(&(from - 1)) {
                return;
            }
            from -= 1;
        }
        while s.pieces[&to].flags & 1 == 0 {
            if !s.pieces.contains_key(&(to + 1)) {
                return;
            }
            to += 1;
        }
        if flags & 4 != 0 {
            self.deliver(stream, from, to);
        } else {
            let ssn = s.pieces[&from].ssn;
            if (ssn.wrapping_sub(s.next_ssn) as i16) < 0 {
                // A number that has been and gone: nobody is waiting for it.
                for at in from..=to {
                    self.held = self.held.saturating_sub(s.pieces.remove(&at).map_or(0, |p| cost(p.data.len())));
                }
                return;
            }
            s.ready.insert(ssn, (from, to));
            self.in_order(stream);
        }
        let _ = now;
    }

    /// Hand over the messages of a stream that are whole and next in line.
    fn in_order(&mut self, stream: u16) {
        loop {
            let Some(s) = self.streams.get_mut(&stream) else { return };
            let Some((from, to)) = s.ready.remove(&s.next_ssn) else { return };
            s.next_ssn = s.next_ssn.wrapping_add(1);
            self.deliver(stream, from, to);
            if self.state == State::Closed {
                return;
            }
        }
    }

    fn deliver(&mut self, stream: u16, from: u64, to: u64) {
        let Some(s) = self.streams.get_mut(&stream) else { return };
        let mut data = Vec::new();
        let mut ppid = 0;
        for at in from..=to {
            if let Some(p) = s.pieces.remove(&at) {
                self.held = self.held.saturating_sub(cost(p.data.len()));
                ppid = p.ppid;
                if data.len() + p.data.len() <= self.max_message {
                    data.extend_from_slice(&p.data);
                } else {
                    // More than was said would be taken: that is the end of it.
                    return self.close();
                }
            }
        }
        self.unread += data.len();
        self.events.push_back(Event::Message { stream, ppid, data });
    }

    /// So much of what was handed over has been read.
    pub fn read(&mut self, bytes: usize, now: Instant) {
        let full = self.held + self.unread > ROOM / 2;
        self.unread = self.unread.saturating_sub(bytes);
        if full && self.held + self.unread <= ROOM / 2 && self.state == State::Established {
            // There is room again, and the other side may be waiting to hear it.
            self.sack = true;
            self.flush(now);
        }
    }

    /// The other side gave up on everything up to a number: nothing before it is waited for.
    fn forwarded(&mut self, body: &[u8]) {
        let Some(upto) = be32(body, 0) else { return };
        if self.state != State::Established {
            return;
        }
        self.sack = true;
        let ahead = upto.wrapping_sub(self.cum as u32);
        if ahead == 0 || ahead > 1 << 31 {
            return;
        }
        self.cum += ahead as u64;
        self.seen.drain(..(ahead as usize).min(self.seen.len()));
        while self.seen.front() == Some(&true) {
            self.seen.pop_front();
            self.cum += 1;
        }
        let cum = self.cum;
        let mut touched = Vec::new();
        // Streams in order skip to after the messages given up.
        for pair in body.get(4..).unwrap_or(&[]).chunks_exact(4).take(1024) {
            let (stream, ssn) = (u16::from_be_bytes([pair[0], pair[1]]), u16::from_be_bytes([pair[2], pair[3]]));
            let s = self.streams.entry(stream).or_default();
            if (ssn.wrapping_sub(s.next_ssn) as i16) >= 0 {
                s.next_ssn = ssn.wrapping_add(1);
            }
            touched.push(stream);
        }
        // Pieces of messages that will never be whole are let go.
        for (id, s) in self.streams.iter_mut() {
            let next = s.next_ssn;
            let mut gone = doomed(s, cum);
            for (ssn, (from, to)) in &s.ready {
                if (ssn.wrapping_sub(next) as i16) < 0 {
                    gone.extend(*from..=*to);
                }
            }
            for at in gone {
                if let Some(p) = s.pieces.remove(&at) {
                    self.held = self.held.saturating_sub(cost(p.data.len()));
                }
            }
            s.ready.retain(|ssn, _| (ssn.wrapping_sub(next) as i16) >= 0);
            touched.push(*id);
        }
        touched.sort_unstable();
        touched.dedup();
        for stream in touched {
            self.in_order(stream);
        }
    }

    fn acked(&mut self, body: &[u8], now: Instant) {
        let (Some(cum), Some(room), Some(gaps), Some(dups)) = (be32(body, 0), be32(body, 4), be16(body, 8), be16(body, 10)) else { return };
        if body.len() < 12 + gaps as usize * 4 + dups as usize * 4 || after(cum, self.next_tsn.wrapping_sub(1)) {
            return;
        }
        let before = self.sent.front().map(|c| c.tsn);
        let mut newly = 0;
        let mut rtt = None;
        while self.sent.front().is_some_and(|c| !after(c.tsn, cum)) {
            let c = self.sent.pop_front().unwrap();
            if !c.acked && !c.abandoned {
                newly += c.data.len();
                if !c.again {
                    self.flight = self.flight.saturating_sub(c.data.len());
                }
                if c.times == 1 {
                    rtt = Some(now.saturating_duration_since(c.sent));
                }
            }
        }
        let moved = before.is_some_and(|b| !after(b, cum));
        // Those that arrived out of order; and those that did not while later ones did.
        let mut highest = None;
        for g in 0..gaps as usize {
            let (Some(from), Some(to)) = (be16(body, 12 + g * 4), be16(body, 14 + g * 4)) else { break };
            for c in self.sent.iter_mut() {
                let d = c.tsn.wrapping_sub(cum);
                if d >= from as u32 && d <= to as u32 {
                    if !c.acked && !c.abandoned {
                        newly += c.data.len();
                        if !c.again {
                            self.flight = self.flight.saturating_sub(c.data.len());
                        }
                        c.again = false;
                    }
                    c.acked = true;
                    highest = Some(c.tsn);
                }
            }
        }
        if let Some(highest) = highest {
            let mut strike = Vec::new();
            for (i, c) in self.sent.iter_mut().enumerate() {
                if !c.acked && !c.abandoned && !c.again && after(highest, c.tsn) {
                    c.missed = c.missed.saturating_add(1);
                    if c.missed == 3 {
                        strike.push(i);
                    }
                }
            }
            if !strike.is_empty() {
                if self.recovering.is_none() {
                    self.ssthresh = (self.cwnd / 2).max(4 * PACKET);
                    self.cwnd = self.ssthresh;
                    self.grown = 0;
                    self.recovering = Some(self.next_tsn.wrapping_sub(1));
                }
                strike.into_iter().for_each(|i| self.lost(i, now));
            }
        }
        if self.recovering.is_some_and(|r| !after(r, cum)) {
            self.recovering = None;
        }
        if let Some(rtt) = rtt {
            let r = rtt.as_secs_f64();
            match self.srtt {
                None => (self.srtt, self.rttvar) = (Some(r), r / 2.0),
                Some(s) => {
                    self.rttvar = 0.75 * self.rttvar + 0.25 * (s - r).abs();
                    self.srtt = Some(0.875 * s + 0.125 * r);
                }
            }
            self.rto = Duration::from_secs_f64(self.srtt.unwrap_or(r) + 4.0 * self.rttvar).clamp(RTO_LEAST, RTO_MOST);
        }
        if moved {
            self.tries = 0;
            if self.recovering.is_none() {
                if self.cwnd <= self.ssthresh {
                    self.cwnd += newly.min(PACKET);
                } else {
                    self.grown += newly;
                    if self.grown >= self.cwnd {
                        self.grown -= self.cwnd;
                        self.cwnd += PACKET;
                    }
                }
            }
            self.t3 = None;
        }
        self.peer_room = room as usize;
        if self.peer_room < PIECE {
            // It is there, and has no room: that is not a failure to answer.
            self.tries = 0;
        }
        if self.sent.is_empty() {
            self.t3 = None;
            self.flight = 0;
        } else {
            self.t3.get_or_insert(now + self.rto);
        }
        self.forward |= self.sent.front().is_some_and(|c| c.abandoned);
    }

    /// A SHUTDOWN says how far the other side has heard, as a SACK does.
    fn acked_upto(&mut self, cum: u32, now: Instant) {
        let mut body = cum.to_be_bytes().to_vec();
        body.extend_from_slice(&(self.peer_room as u32).to_be_bytes());
        body.extend_from_slice(&[0; 4]);
        self.acked(&body, now);
    }

    fn reconfigure(&mut self, body: &[u8], now: Instant) {
        if self.state != State::Established {
            return;
        }
        for (kind, _, p) in pieces(body, true) {
            match kind {
                // The other side resets what it sends on some streams.
                13 => {
                    let (Some(request), Some(last)) = (be32(p, 0), be32(p, 8)) else { continue };
                    let streams: Vec<u16> = p.get(12..).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).take(1024).collect();
                    let result = if request == self.peer_request {
                        if after(last, self.cum as u32) {
                            // Not everything before the reset has arrived: ask again later.
                            6
                        } else {
                            self.peer_request = self.peer_request.wrapping_add(1);
                            let which: Vec<u16> = if streams.is_empty() { self.streams.keys().copied().collect() } else { streams };
                            for id in &which {
                                if let Some(s) = self.streams.remove(id) {
                                    self.held = self.held.saturating_sub(s.pieces.values().map(|p| cost(p.data.len())).sum());
                                }
                            }
                            self.events.push_back(Event::Reset(which));
                            self.last_result = 1;
                            1
                        }
                    } else if request == self.peer_request.wrapping_sub(1) {
                        self.last_result
                    } else {
                        5
                    };
                    let mut answer = request.to_be_bytes().to_vec();
                    answer.extend_from_slice(&(result as u32).to_be_bytes());
                    self.control.push(chunk(RECONFIG, 0, &param(16, &answer)));
                }
                // It asks us to reset what we send: channels are closed from their own end instead.
                14 => {
                    let Some(request) = be32(p, 0) else { continue };
                    let mut answer = request.to_be_bytes().to_vec();
                    answer.extend_from_slice(&2u32.to_be_bytes());
                    self.control.push(chunk(RECONFIG, 0, &param(16, &answer)));
                }
                16 => {
                    let (Some(request), Some(result)) = (be32(p, 0), be32(p, 4)) else { continue };
                    if request != self.my_request {
                        continue;
                    }
                    let Some((streams, _, at)) = &mut self.reset_asked else { continue };
                    if result == 6 {
                        *at = now + self.rto;
                        continue;
                    }
                    let streams = std::mem::take(streams);
                    self.reset_asked = None;
                    self.my_request = self.my_request.wrapping_add(1);
                    streams.iter().for_each(|s| _ = self.out_ssn.remove(s));
                    self.events.push_back(Event::ResetDone(streams));
                }
                _ => {}
            }
        }
    }
}

/// The pieces of a stream that belong to messages which cannot become whole any more, now that
/// nothing up to `cum` is still to come.
fn doomed(s: &Inbound, cum: u64) -> Vec<u64> {
    let keys: Vec<(u64, u8)> = s.pieces.iter().map(|(at, p)| (*at, p.flags)).collect();
    let mut gone = Vec::new();
    let mut i = 0;
    while i < keys.len() {
        // A run of pieces with nothing missing between them, and in it one message after another.
        let mut j = i;
        while j + 1 < keys.len() && keys[j + 1].0 == keys[j].0 + 1 {
            j += 1;
        }
        let mut at = i;
        while at <= j {
            let mut end = at;
            while keys[end].1 & 1 == 0 && end < j && keys[end + 1].1 & 2 == 0 {
                end += 1;
            }
            let no_start = keys[at].1 & 2 == 0 && (at > i || keys[at].0 <= cum + 1);
            let no_end = keys[end].1 & 1 == 0 && (end < j || keys[end].0 < cum);
            if no_start || no_end {
                gone.extend(keys[at..=end].iter().map(|k| k.0));
            }
            at = end + 1;
        }
        i = j + 1;
    }
    gone
}

fn data_chunk(c: &Chunk) -> Vec<u8> {
    let mut body = c.tsn.to_be_bytes().to_vec();
    body.extend_from_slice(&c.stream.to_be_bytes());
    body.extend_from_slice(&c.ssn.to_be_bytes());
    body.extend_from_slice(&c.ppid.to_be_bytes());
    body.extend_from_slice(&c.data);
    chunk(DATA, c.flags, &body)
}

/// What a hello says of who sends it.
struct Peer {
    tag: u32,
    room: u32,
    first: u32,
    gives_up: bool,
    resets: bool,
}

impl Peer {
    fn read(body: &[u8]) -> Option<Peer> {
        let (tag, room, first) = (be32(body, 0)?, be32(body, 4)?, be32(body, 12)?);
        if tag == 0 || be16(body, 8)? == 0 || be16(body, 10)? == 0 {
            return None;
        }
        let params = pieces(body.get(16..)?, true);
        let extra: Vec<u8> = params.iter().filter(|p| p.0 == 0x8008).flat_map(|p| p.2.iter().copied()).collect();
        Some(Peer { tag, room, first, gives_up: params.iter().any(|p| p.0 == 0xC000) || extra.contains(&FORWARD_TSN), resets: extra.contains(&RECONFIG) })
    }

    fn write(&self) -> Vec<u8> {
        let mut b = self.tag.to_be_bytes().to_vec();
        b.extend_from_slice(&self.room.to_be_bytes());
        b.extend_from_slice(&self.first.to_be_bytes());
        b.extend_from_slice(&[self.gives_up as u8, self.resets as u8]);
        b
    }

    fn unwrite(b: &[u8]) -> Option<Peer> {
        Some(Peer { tag: be32(b, 0)?, room: be32(b, 4)?, first: be32(b, 8)?, gives_up: *b.get(12)? == 1, resets: *b.get(13)? == 1 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A network between two: it may lose packets, and it hands them over in the order `shuffle` makes.
    struct Net {
        seed: u64,
        loss: u64,
        shuffle: bool,
    }

    impl Net {
        fn roll(&mut self) -> u64 {
            self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.seed >> 33
        }
        fn carry(&mut self, a: &mut Association, b: &mut Association, now: Instant) -> bool {
            let (mut to_b, mut to_a) = (std::mem::take(&mut a.out), std::mem::take(&mut b.out));
            let any = !to_a.is_empty() || !to_b.is_empty();
            if self.shuffle {
                to_b.reverse();
                to_a.reverse();
            }
            for p in to_b {
                assert!(p.len() <= PACKET);
                if self.roll() % 100 >= self.loss {
                    b.handle(&p, now);
                }
            }
            for p in to_a {
                if self.roll() % 100 >= self.loss {
                    a.handle(&p, now);
                }
            }
            any
        }
        /// Let time pass until nothing moves any more.
        fn run(&mut self, a: &mut Association, b: &mut Association, now: &mut Instant, most: usize) {
            let mut quiet = 0;
            for _ in 0..most {
                if self.carry(a, b, *now) {
                    quiet = 0;
                    continue;
                }
                quiet += 1;
                if quiet > 3 && a.sent.is_empty() && b.sent.is_empty() && a.queue.is_empty() && b.queue.is_empty() && a.reset_asked.is_none() && b.reset_asked.is_none() {
                    break;
                }
                *now += Duration::from_millis(250);
                a.tick(*now);
                b.tick(*now);
            }
        }
    }

    fn pair(net: &mut Net) -> (Association, Association, Instant) {
        let mut now = Instant::now();
        let (mut a, mut b) = (Association::new(5000, 5000, 262_144, now), Association::new(5000, 5000, 262_144, now));
        // Both say hello at once, as browsers do.
        a.start(now);
        b.start(now);
        net.run(&mut a, &mut b, &mut now, 200);
        assert_eq!((a.state(), b.state()), (State::Established, State::Established));
        assert_eq!((a.events.pop_front(), b.events.pop_front()), (Some(Event::Connected), Some(Event::Connected)));
        (a, b, now)
    }

    fn messages(a: &mut Association) -> Vec<(u16, u32, Vec<u8>)> {
        let mut got = Vec::new();
        a.events.retain(|e| !matches!(e, Event::Sent { .. }));
        while let Some(Event::Message { .. }) = a.events.front() {
            let Some(Event::Message { stream, ppid, data }) = a.events.pop_front() else { unreachable!() };
            got.push((stream, ppid, data));
        }
        got
    }

    fn body(n: usize, salt: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(salt)).collect()
    }

    #[test]
    fn the_checksum_is_crc32c() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
        assert_eq!(crc32c(&[0; 32]), 0x8A91_36AA);
    }

    #[test]
    fn messages_small_and_large_cross_both_ways() {
        let mut net = Net { seed: 1, loss: 0, shuffle: false };
        let (mut a, mut b, mut now) = pair(&mut net);
        assert!(a.send(1, 51, b"hello".to_vec(), Effort::default(), now));
        assert!(a.send(1, 53, body(200_000, 1), Effort::default(), now));
        assert!(b.send(2, 53, body(70_000, 2), Effort { unordered: true, ..Effort::default() }, now));
        assert!(a.send(1, 51, b"after".to_vec(), Effort::default(), now));
        assert!(a.queued() > 0);
        net.run(&mut a, &mut b, &mut now, 2000);
        let sent: usize = a.events.iter().map(|e| if let Event::Sent { stream: 1, bytes } = e { *bytes } else { 0 }).sum();
        assert_eq!(sent, 200_010);
        assert_eq!(messages(&mut b), vec![(1, 51, b"hello".to_vec()), (1, 53, body(200_000, 1)), (1, 51, b"after".to_vec())]);
        assert_eq!(messages(&mut a), vec![(2, 53, body(70_000, 2))]);
        assert_eq!((a.queued(), a.flight, b.held, a.held), (0, 0, 0, 0));
    }

    #[test]
    fn what_is_lost_or_out_of_order_still_arrives_once_and_in_order() {
        for (seed, loss, shuffle) in [(7, 10, false), (8, 0, true), (9, 25, true)] {
            let mut net = Net { seed, loss: 0, shuffle: false };
            let (mut a, mut b, mut now) = pair(&mut net);
            (net.loss, net.shuffle) = (loss, shuffle);
            let mut want = Vec::new();
            for i in 0..40u32 {
                let data = body(1 + (i as usize * 977) % 9000, i as u8);
                assert!(a.send(3, 53, data.clone(), Effort::default(), now));
                want.push((3, 53, data));
            }
            let big = body(120_000, 77);
            assert!(b.send(4, 53, big.clone(), Effort::default(), now));
            net.run(&mut a, &mut b, &mut now, 20_000);
            assert_eq!(messages(&mut b), want, "loss {loss}");
            assert_eq!(messages(&mut a), vec![(4, 53, big)]);
            assert_eq!((a.state(), b.state()), (State::Established, State::Established));
        }
    }

    #[test]
    fn a_message_not_to_be_sent_again_is_given_up() {
        let mut net = Net { seed: 3, loss: 0, shuffle: false };
        let (mut a, mut b, mut now) = pair(&mut net);
        // While nothing gets through, one message that may not be sent again and one that has a time.
        net.loss = 100;
        assert!(a.send(5, 51, body(3000, 1), Effort { retransmits: Some(0), ..Effort::default() }, now));
        assert!(a.send(5, 51, b"short lived".to_vec(), Effort { lifetime: Some(Duration::from_millis(300)), ..Effort::default() }, now));
        for _ in 0..12 {
            net.carry(&mut a, &mut b, now);
            now += Duration::from_millis(250);
            a.tick(now);
        }
        net.loss = 0;
        assert!(a.send(5, 51, b"this one counts".to_vec(), Effort::default(), now));
        net.run(&mut a, &mut b, &mut now, 400);
        assert_eq!(messages(&mut b), vec![(5, 51, b"this one counts".to_vec())]);
        assert!(a.sent.is_empty() && b.held == 0);
    }

    #[test]
    fn streams_are_reset_and_used_again() {
        let mut net = Net { seed: 4, loss: 5, shuffle: false };
        let (mut a, mut b, mut now) = pair(&mut net);
        for i in 0..3u8 {
            assert!(a.send(9, 51, vec![i; 2000], Effort::default(), now));
        }
        a.reset(9, now);
        assert!(!a.send(9, 51, b"too late".to_vec(), Effort::default(), now));
        net.run(&mut a, &mut b, &mut now, 2000);
        assert_eq!(messages(&mut b).len(), 3);
        assert_eq!(b.events.pop_front(), Some(Event::Reset(vec![9])));
        a.events.retain(|e| !matches!(e, Event::Sent { .. }));
        assert_eq!(a.events.pop_front(), Some(Event::ResetDone(vec![9])));
        // The other direction too, and then the numbers start again.
        b.reset(9, now);
        net.run(&mut a, &mut b, &mut now, 2000);
        assert_eq!(a.events.pop_front(), Some(Event::Reset(vec![9])));
        assert_eq!(b.events.pop_front(), Some(Event::ResetDone(vec![9])));
        assert!(a.send(9, 51, b"again".to_vec(), Effort::default(), now));
        net.run(&mut a, &mut b, &mut now, 2000);
        assert_eq!(messages(&mut b), vec![(9, 51, b"again".to_vec())]);
    }

    #[test]
    fn it_ends_when_either_says_so() {
        let mut net = Net { seed: 5, loss: 0, shuffle: false };
        let (mut a, mut b, mut now) = pair(&mut net);
        a.send(1, 51, b"last words".to_vec(), Effort::default(), now);
        a.shutdown(now);
        net.run(&mut a, &mut b, &mut now, 200);
        assert_eq!(messages(&mut b).len(), 1);
        assert_eq!((a.state(), b.state()), (State::Closed, State::Closed));
        assert_eq!(b.events.pop_front(), Some(Event::Closed(false, None)));
        let (mut a, mut b, mut now) = pair(&mut net);
        a.close();
        net.run(&mut a, &mut b, &mut now, 20);
        assert_eq!(b.events.pop_front(), Some(Event::Closed(true, Some(USER_ABORT))));
        // Nobody there: it gives up.
        let mut alone = Association::new(5000, 5000, 1000, now);
        alone.start(now);
        for _ in 0..200 {
            now += Duration::from_secs(1);
            alone.tick(now);
        }
        assert_eq!(alone.state(), State::Closed);
        assert!(alone.out.len() <= GIVE_UP as usize + 1);
    }

    #[test]
    fn a_page_that_does_not_read_holds_the_other_side_back() {
        let mut net = Net { seed: 11, loss: 0, shuffle: false };
        let (mut a, mut b, mut now) = pair(&mut net);
        let mut want = 0;
        for i in 0..40u8 {
            assert!(a.send(1, 53, body(100_000, i), Effort::default(), now));
            want += 100_000;
        }
        // For minutes, nobody reads: what is handed over stays within bounds, and nobody gives up.
        net.run(&mut a, &mut b, &mut now, 2000);
        assert!(b.unread <= 3 * ROOM && a.queued() > 0, "{} {}", b.unread, a.queued());
        assert_eq!((a.state(), b.state()), (State::Established, State::Established));
        // Then it is read, and the rest comes.
        let mut got = 0;
        for _ in 0..400 {
            let n: usize = messages(&mut b).iter().map(|m| m.2.len()).sum();
            got += n;
            b.read(n, now);
            net.run(&mut a, &mut b, &mut now, 20);
        }
        assert_eq!((got, a.queued(), b.held, b.unread), (want, 0, 0, 0));
    }

    /// Real packets with bytes changed, cut off or doubled (and the checksum made right again).
    #[test]
    fn damaged_packets_never_panic() {
        let mut net = Net { seed: 12, loss: 0, shuffle: false };
        for round in 0..60u64 {
            let (mut a, mut b, mut now) = pair(&mut net);
            for i in 0..6u8 {
                a.send(i as u16, 53, body(3000, i), Effort { unordered: i % 2 == 0, retransmits: (i % 3 == 0).then_some(0), lifetime: None }, now);
            }
            a.reset(1, now);
            b.send(1, 53, body(5000, 3), Effort::default(), now);
            for _ in 0..12 {
                for (from_a, p) in std::mem::take(&mut a.out).into_iter().map(|p| (true, p)).chain(std::mem::take(&mut b.out).into_iter().map(|p| (false, p))).collect::<Vec<_>>() {
                    let mut bad = p.clone();
                    for _ in 0..1 + net.roll() % 4 {
                        let at = 12 + net.roll() as usize % (bad.len() - 12);
                        match net.roll() % 4 {
                            0 => bad[at] = net.roll() as u8,
                            1 => bad[at] = [0, 0xff, 0x7f, 0x80][net.roll() as usize % 4],
                            2 if at > 16 => bad.truncate(at),
                            _ => bad.extend_from_within(at..),
                        }
                    }
                    bad[8..12].fill(0);
                    let sum = crc32c(&bad).to_le_bytes();
                    bad[8..12].copy_from_slice(&sum);
                    let to = if from_a { &mut b } else { &mut a };
                    to.handle(&bad, now);
                    if round % 2 == 0 {
                        to.handle(&p, now);
                    }
                }
                now += Duration::from_millis(300);
                a.tick(now);
                b.tick(now);
                assert!(a.held <= ROOM + 262_144 + 2 * PACKET && b.held <= ROOM + 262_144 + 2 * PACKET);
            }
        }
    }

    #[test]
    fn hostile_packets_do_no_harm() {
        let mut net = Net { seed: 6, loss: 0, shuffle: false };
        let (a, mut b, now) = pair(&mut net);
        // Rubbish, a wrong checksum, a wrong tag, and chunks whose lengths lie.
        b.handle(&[0xff; 64], now);
        let good = |b: &Association, chunks: &[u8]| a.packet(b.my_tag, chunks);
        let mut bad = good(&b, &chunk(HEARTBEAT, 0, &[1, 2, 3, 4]));
        bad[9] ^= 1;
        b.handle(&bad, now);
        b.handle(&a.packet(b.my_tag ^ 1, &chunk(HEARTBEAT, 0, &[1, 2, 3, 4])), now);
        assert!(b.out.is_empty());
        for kind in [DATA, INIT, INIT_ACK, SACK, COOKIE_ECHO, RECONFIG, FORWARD_TSN, 77, 200] {
            for len in [0u16, 3, 4, 5, 8, 15, 16, 17, 400, 65535] {
                let mut c = vec![kind, 3];
                c.extend_from_slice(&len.to_be_bytes());
                c.extend_from_slice(&[0x41; 40]);
                b.handle(&good(&b, &c), now);
                b.handle(&a.packet(0, &c), now);
            }
        }
        b.out.clear();
        assert_eq!(b.state(), State::Established);
        // An acknowledgement of what was never sent, and one that claims a great many gaps.
        let mut sack = b.next_tsn.wrapping_add(1000).to_be_bytes().to_vec();
        sack.extend_from_slice(&[0, 1, 0, 0, 0xff, 0xff, 0xff, 0xff]);
        b.handle(&good(&b, &chunk(SACK, 0, &sack)), now);
        // A message that never ends: more than was said would be taken, and it is over.
        let mut tsn = (b.cum as u32).wrapping_add(1);
        for _ in 0..2000 {
            let mut d = tsn.to_be_bytes().to_vec();
            d.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 51]);
            d.extend_from_slice(&[0x61; 1100]);
            b.handle(&good(&b, &chunk(DATA, 0, &d)), now);
            tsn = tsn.wrapping_add(1);
            b.read(usize::MAX, now);
            assert!(b.held <= ROOM + 262_144 + 2 * PACKET);
        }
        assert_eq!(b.state(), State::Closed);
        assert!(!messages(&mut b).iter().any(|m| m.2.len() > 262_144));
        // Pieces far ahead, and everywhere at once, are not kept beyond the room there is.
        let (a, mut b, _) = pair(&mut net);
        let first = (b.cum as u32).wrapping_add(2);
        for i in 0..20_000u32 {
            let mut d = first.wrapping_add(i.wrapping_mul(7919) % 100_000).to_be_bytes().to_vec();
            d.extend_from_slice(&((i % 3000) as u16).to_be_bytes());
            d.extend_from_slice(&[0, 0, 0, 0, 0, 51]);
            d.extend_from_slice(&[0x62; 1100]);
            b.handle(&a.packet(b.my_tag, &chunk(DATA, 3, &d)), now);
            b.read(usize::MAX, now);
            assert!(b.held <= ROOM && b.seen.len() <= AHEAD);
        }
        b.out.clear();
        // And then the other side gives up on all of it: the room is free again.
        let mut f = first.wrapping_add(200_000).to_be_bytes().to_vec();
        f.extend_from_slice(&[0, 5, 0, 9]);
        b.handle(&a.packet(b.my_tag, &chunk(FORWARD_TSN, 0, &f)), now);
        assert_eq!(b.held, 0);
        // Tiny pieces of a message that never ends cost more than their bytes, and end sooner for it.
        let (a, mut b, _) = pair(&mut net);
        let first = (b.cum as u32).wrapping_add(1);
        let mut n = 0u32;
        while b.state() == State::Established {
            let mut d = first.wrapping_add(n).to_be_bytes().to_vec();
            d.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 51, 0x61]);
            b.handle(&a.packet(b.my_tag, &chunk(DATA, if n == 0 { 2 } else { 0 }, &d)), now);
            n += 1;
            assert!(n < 3000);
        }
        // A cookie that we did not make is not taken.
        let mut c = Association::new(5000, 5000, 1000, now);
        c.handle(&a.packet(c.my_tag, &chunk(COOKIE_ECHO, 0, &[9; 54])), now);
        assert_eq!(c.state(), State::New);
    }
}
