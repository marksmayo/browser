//! DTLS 1.2 (RFC 6347) as WebRTC uses it: both sides show a certificate of their own making, and
//! each holds the other's to the fingerprint it was told (RFC 8122, RFC 8842).
//!
//! Keys are agreed by ECDHE (X25519 or P-256) and records are sealed with AES-128-GCM or
//! ChaCha20-Poly1305. The primitives are `ring`'s; what is here is the handshake, the PRF built on
//! HMAC, and the framing. There is no I/O: datagrams come in through `handle`, and those to send
//! are left in `out`.
//!
//! All of this reads what strangers send. Nothing indexes past what was checked, lengths are
//! capped, and whatever does not fit is dropped without a word, as the RFC asks.

use super::cert::{self, Certificate, Key};
use ring::{aead, agreement, digest, hmac};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

const VERSION: [u8; 2] = [0xfe, 0xfd];
const CHANGE: u8 = 20;
const ALERT: u8 = 21;
const HANDSHAKE: u8 = 22;
const DATA: u8 = 23;

const CLIENT_HELLO: u8 = 1;
const SERVER_HELLO: u8 = 2;
const HELLO_VERIFY: u8 = 3;
const CERTIFICATE: u8 = 11;
const SERVER_KEY: u8 = 12;
const CERTIFICATE_REQUEST: u8 = 13;
const HELLO_DONE: u8 = 14;
const CERTIFICATE_VERIFY: u8 = 15;
const CLIENT_KEY: u8 = 16;
const FINISHED: u8 = 20;

/// ECDHE with an ECDSA or RSA certificate, AES-128-GCM or ChaCha20-Poly1305, SHA-256.
const SUITES: [u16; 4] = [0xC02B, 0xC02F, 0xCCA9, 0xCCA8];
const X25519: u16 = 29;
const SECP256R1: u16 = 23;
/// Datagrams are kept under what every path carries, and a handshake message under what any real
/// one needs.
const MTU: usize = 1200;
const PIECE: usize = 1000;
const LARGEST_MESSAGE: usize = 32 * 1024;
const FIRST_WAIT: Duration = Duration::from_millis(400);
const TRIES: u32 = 9;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    New,
    Connecting,
    Connected,
    Closed,
    Failed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::New => "new",
            State::Connecting => "connecting",
            State::Connected => "connected",
            State::Closed => "closed",
            State::Failed => "failed",
        }
    }
}

/// What comes next in the handshake.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    ClientHello,
    ServerHello,
    ServerCertificate,
    ServerKey,
    RequestOrDone,
    Done,
    ClientCertificate,
    ClientKey,
    Verify,
    Change,
    Finished,
    Over,
}

struct Keys {
    seal: aead::LessSafeKey,
    open: aead::LessSafeKey,
    seal_iv: Vec<u8>,
    open_iv: Vec<u8>,
    chacha: bool,
}

enum Sent {
    Message(Vec<u8>),
    Change,
}

struct Partial {
    kind: u8,
    data: Vec<u8>,
    filled: usize,
}

pub struct Dtls {
    client: bool,
    cert: Arc<Certificate>,
    /// The fingerprints the other side's certificate may have: the hash by name, and its bytes.
    expected: Vec<(String, Vec<u8>)>,
    /// Ask whoever says hello to say it again with a cookie (RFC 6347, 4.2.1).
    pub cookies: bool,
    state: State,
    step: Step,
    pub out: Vec<Vec<u8>>,
    /// What the other side sent for the application.
    pub inbox: VecDeque<Vec<u8>>,
    /// Why it failed, if it did.
    pub error: String,
    client_random: [u8; 32],
    server_random: [u8; 32],
    secret: [u8; 32],
    cookie: Vec<u8>,
    suite: u16,
    group: u16,
    extended: bool,
    renegotiation: bool,
    point_formats: bool,
    requested: bool,
    /// The server asked for the hello to be said again, with a cookie; it is asked only once.
    verified: bool,
    ecdh: Option<agreement::EphemeralPrivateKey>,
    peer_key: Option<Key>,
    peer_cert: Vec<u8>,
    master: Vec<u8>,
    keys: Option<Keys>,
    transcript: Vec<u8>,
    /// The message numbers: the next of ours, the next of theirs.
    send_seq: u16,
    recv_seq: u16,
    partial: Vec<(u16, Partial)>,
    /// Record numbers written, for the epochs 0 and 1; and whether each side has changed to 1.
    written: [u64; 2],
    sealed: bool,
    opened: bool,
    /// Records of epoch 1 seen: the highest number, and which of the 64 before it.
    window: (u64, u64),
    seen_any: bool,
    flight: Vec<(u16, Sent)>,
    again: Option<Instant>,
    wait: Duration,
    tries: u32,
    resent: Option<Instant>,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
    b
}

/// The pseudo-random function of TLS 1.2 (RFC 5246, section 5) with SHA-256.
pub fn prf(secret: &[u8], label: &[u8], seed: &[u8], n: usize) -> Vec<u8> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let seed = [label, seed].concat();
    let mut a = hmac::sign(&key, &seed);
    let mut out = Vec::with_capacity(n + 32);
    while out.len() < n {
        let mut ctx = hmac::Context::with_key(&key);
        ctx.update(a.as_ref());
        ctx.update(&seed);
        out.extend_from_slice(ctx.sign().as_ref());
        a = hmac::sign(&key, a.as_ref());
    }
    out.truncate(n);
    out
}

/// A reader of bytes that answers `None` instead of going past the end.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
    fn u24(&mut self) -> Option<usize> {
        self.take(3).map(|b| (b[0] as usize) << 16 | (b[1] as usize) << 8 | b[2] as usize)
    }
    /// A run of bytes with its length before it, in `width` bytes.
    fn run(&mut self, width: usize) -> Option<&'a [u8]> {
        let n = match width {
            1 => self.u8()? as usize,
            2 => self.u16()? as usize,
            _ => self.u24()?,
        };
        self.take(n)
    }
    fn done(&self) -> bool {
        self.0.is_empty()
    }
}

fn with_len(width: usize, body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32).to_be_bytes()[4 - width..].to_vec();
    out.extend_from_slice(body);
    out
}

fn extension(kind: u16, body: &[u8]) -> Vec<u8> {
    [&kind.to_be_bytes()[..], &with_len(2, body)].concat()
}

fn curve(group: u16) -> Option<&'static agreement::Algorithm> {
    match group {
        X25519 => Some(&agreement::X25519),
        SECP256R1 => Some(&agreement::ECDH_P256),
        _ => None,
    }
}

impl Dtls {
    /// `expected`: the fingerprints from the other side's session description.
    pub fn new(client: bool, cert: Arc<Certificate>, expected: Vec<(String, Vec<u8>)>) -> Dtls {
        Dtls {
            client,
            cert,
            expected,
            cookies: false,
            state: State::New,
            step: if client { Step::ServerHello } else { Step::ClientHello },
            out: Vec::new(),
            inbox: VecDeque::new(),
            error: String::new(),
            client_random: random(),
            server_random: random(),
            secret: random(),
            cookie: Vec::new(),
            suite: 0,
            group: 0,
            extended: false,
            renegotiation: false,
            point_formats: false,
            requested: false,
            verified: false,
            ecdh: None,
            peer_key: None,
            peer_cert: Vec::new(),
            master: Vec::new(),
            keys: None,
            transcript: Vec::new(),
            send_seq: 0,
            recv_seq: 0,
            partial: Vec::new(),
            written: [0; 2],
            sealed: false,
            opened: false,
            window: (0, 0),
            seen_any: false,
            flight: Vec::new(),
            again: None,
            wait: FIRST_WAIT,
            tries: 0,
            resent: None,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn is_client(&self) -> bool {
        self.client
    }

    /// The certificate the other side showed, once it has.
    pub fn peer_certificate(&self) -> &[u8] {
        &self.peer_cert
    }

    /// Begin: the client says hello; the server waits for it.
    pub fn start(&mut self, now: Instant) {
        if self.state != State::New {
            return;
        }
        self.state = State::Connecting;
        if self.client {
            self.say_hello(now);
        }
    }

    /// When to call `tick` at the latest.
    pub fn deadline(&self) -> Option<Instant> {
        self.again
    }

    pub fn tick(&mut self, now: Instant) {
        if self.state != State::Connecting || self.again.is_none_or(|t| t > now) {
            return;
        }
        self.tries += 1;
        if self.tries > TRIES {
            return self.fail(0, "the other side did not answer the handshake");
        }
        self.wait = (self.wait * 2).min(Duration::from_secs(4));
        self.send_flight(now);
    }

    /// Keys for something carried beside this connection, such as SRTP (RFC 5705).
    pub fn export(&self, label: &[u8], n: usize) -> Option<Vec<u8>> {
        (self.state == State::Connected).then(|| prf(&self.master, label, &[self.client_random, self.server_random].concat(), n))
    }

    // ------------------------------------------------------------ records

    fn record(&mut self, kind: u8, epoch: u16, body: &[u8]) -> Vec<u8> {
        let number = (epoch as u64) << 48 | self.written[epoch as usize & 1];
        self.written[epoch as usize & 1] += 1;
        let mut out = vec![kind, VERSION[0], VERSION[1]];
        out.extend_from_slice(&number.to_be_bytes());
        match (&self.keys, epoch) {
            (Some(k), 1) => {
                let mut aad = number.to_be_bytes().to_vec();
                aad.extend_from_slice(&[kind, VERSION[0], VERSION[1], (body.len() >> 8) as u8, body.len() as u8]);
                let mut sealed = body.to_vec();
                let nonce = nonce(&k.seal_iv, number, k.chacha);
                let Ok(tag) = k.seal.seal_in_place_separate_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::from(&aad), &mut sealed) else { return Vec::new() };
                let explicit = if k.chacha { &[][..] } else { &number.to_be_bytes()[..] };
                out.extend_from_slice(&((explicit.len() + sealed.len() + 16) as u16).to_be_bytes());
                out.extend_from_slice(explicit);
                out.extend_from_slice(&sealed);
                out.extend_from_slice(tag.as_ref());
            }
            _ => {
                out.extend_from_slice(&(body.len() as u16).to_be_bytes());
                out.extend_from_slice(body);
            }
        }
        out
    }

    /// Send the flight (again): each message in pieces that fit, records packed into datagrams.
    fn send_flight(&mut self, now: Instant) {
        let flight = std::mem::take(&mut self.flight);
        let mut datagram = Vec::new();
        let mut records = Vec::new();
        for (epoch, item) in &flight {
            match item {
                Sent::Change => records.push(self.record(CHANGE, *epoch, &[1])),
                Sent::Message(m) => {
                    let (head, body) = m.split_at(12);
                    let mut at = 0;
                    loop {
                        let n = (body.len() - at).min(PIECE);
                        let mut piece = head[..6].to_vec();
                        piece.extend_from_slice(&(at as u32).to_be_bytes()[1..]);
                        piece.extend_from_slice(&(n as u32).to_be_bytes()[1..]);
                        piece.extend_from_slice(&body[at..at + n]);
                        records.push(self.record(HANDSHAKE, *epoch, &piece));
                        at += n;
                        if at >= body.len() {
                            break;
                        }
                    }
                }
            }
        }
        for r in records {
            if !datagram.is_empty() && datagram.len() + r.len() > MTU {
                self.out.push(std::mem::take(&mut datagram));
            }
            datagram.extend_from_slice(&r);
        }
        if !datagram.is_empty() {
            self.out.push(datagram);
        }
        self.flight = flight;
        // The last flight of all is sent again only when the other side asks again.
        self.again = (self.state == State::Connecting).then(|| now + self.wait);
    }

    /// A handshake message of ours: numbered, and remembered for the Finished messages.
    fn message(&mut self, kind: u8, body: &[u8]) -> Vec<u8> {
        let mut m = vec![kind];
        m.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        m.extend_from_slice(&self.send_seq.to_be_bytes());
        m.extend_from_slice(&[0, 0, 0]);
        m.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        m.extend_from_slice(body);
        self.send_seq += 1;
        self.transcript.extend_from_slice(&m);
        m
    }

    fn fail(&mut self, alert: u8, why: &str) {
        if matches!(self.state, State::Failed | State::Closed) {
            return;
        }
        if alert != 0 {
            let r = self.record(ALERT, self.sealed as u16, &[2, alert]);
            self.out.push(r);
        }
        self.error = why.to_string();
        self.state = State::Failed;
        self.again = None;
        self.keys = None;
    }

    /// Say goodbye. Nothing is read or sent after it.
    pub fn close(&mut self) {
        if self.state == State::Connected {
            let r = self.record(ALERT, 1, &[1, 0]);
            self.out.push(r);
        }
        if self.state != State::Failed {
            self.state = State::Closed;
        }
        self.again = None;
        self.keys = None;
    }

    /// Send for the application. False if there is no connection to send on.
    pub fn send(&mut self, data: &[u8]) -> bool {
        if self.state != State::Connected || data.len() > 16384 {
            return false;
        }
        let r = self.record(DATA, 1, data);
        self.out.push(r);
        true
    }

    /// A datagram arrived.
    pub fn handle(&mut self, datagram: &[u8], now: Instant) {
        let mut r = Reader(datagram);
        while !r.done() && !matches!(self.state, State::Failed | State::Closed) {
            let (Some(kind), Some(version), Some(number), Some(body)) = (r.u8(), r.take(2), r.take(8), r.run(2)) else { return };
            if version[0] != 0xfe {
                return;
            }
            let number = u64::from_be_bytes(number.try_into().unwrap_or_default());
            let (epoch, seq) = ((number >> 48) as u16, number & 0xffff_ffff_ffff);
            match epoch {
                0 if !self.opened || kind == HANDSHAKE => self.plain(kind, body, now),
                1 if self.opened => {
                    if let Some(text) = self.unseal(kind, number, seq, body) {
                        self.plain(kind, &text, now);
                    }
                }
                _ => {}
            }
        }
    }

    fn unseal(&mut self, kind: u8, number: u64, seq: u64, body: &[u8]) -> Option<Vec<u8>> {
        let k = self.keys.as_ref()?;
        // Seen before, or too old to tell?
        let (top, mask) = self.window;
        if self.seen_any && seq <= top && (top - seq >= 64 || mask >> (top - seq) & 1 == 1) {
            return None;
        }
        let (explicit, sealed) = if k.chacha { (number.to_be_bytes().to_vec(), body) } else { (body.get(..8)?.to_vec(), body.get(8..)?) };
        let len = sealed.len().checked_sub(16)?;
        let mut aad = number.to_be_bytes().to_vec();
        aad.extend_from_slice(&[kind, VERSION[0], VERSION[1], (len >> 8) as u8, len as u8]);
        let nonce = if k.chacha { nonce(&k.open_iv, number, true) } else { [&k.open_iv[..], &explicit[..]].concat().try_into().ok()? };
        let mut buf = sealed.to_vec();
        let n = k.open.open_in_place(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::from(&aad), &mut buf).ok()?.len();
        buf.truncate(n);
        if !self.seen_any || seq > top {
            let by = if self.seen_any { seq - top } else { 64 };
            self.window = (seq, if by >= 64 { 1 } else { mask << by | 1 });
            self.seen_any = true;
        } else {
            self.window.1 |= 1 << (top - seq);
        }
        Some(buf)
    }

    /// A record's contents, in the clear by now.
    fn plain(&mut self, kind: u8, body: &[u8], now: Instant) {
        match kind {
            HANDSHAKE => self.pieces(body, now),
            CHANGE => {
                if self.step == Step::Change && body == [1] && self.keys.is_some() {
                    self.opened = true;
                    self.step = Step::Finished;
                }
            }
            ALERT => {
                if let [level, what] = *body {
                    if what == 0 {
                        self.close();
                    } else if level == 2 {
                        self.fail(0, &format!("the other side gave up (alert {what})"));
                    }
                }
            }
            DATA if self.state == State::Connected && self.opened => {
                if self.inbox.len() < 4096 {
                    self.inbox.push_back(body.to_vec());
                }
            }
            _ => {}
        }
    }

    /// Pieces of handshake messages: put together in order, each message handled when it is whole.
    fn pieces(&mut self, body: &[u8], now: Instant) {
        let mut r = Reader(body);
        while !r.done() {
            let (Some(kind), Some(len), Some(seq), Some(at), Some(piece)) = (r.u8(), r.u24(), r.u16(), r.u24(), r.run(3)) else { return };
            if len > LARGEST_MESSAGE || at + piece.len() > len {
                return;
            }
            if seq < self.recv_seq {
                // It did not get our answer: give it again, but not for every piece that comes.
                if !self.flight.is_empty() && at == 0 && self.resent.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_millis(100)) {
                    self.resent = Some(now);
                    self.send_flight(now);
                }
                continue;
            }
            if seq >= self.recv_seq + 8 {
                continue;
            }
            let i = match self.partial.iter().position(|p| p.0 == seq) {
                Some(i) => i,
                None => {
                    self.partial.push((seq, Partial { kind, data: vec![0; len], filled: 0 }));
                    self.partial.len() - 1
                }
            };
            let p = &mut self.partial[i].1;
            if p.kind != kind || p.data.len() != len {
                // Two messages cannot have one number: the one that starts last is believed.
                if at != 0 {
                    continue;
                }
                *p = Partial { kind, data: vec![0; len], filled: 0 };
            }
            // Pieces are taken in order; one that leaves a hole will come again.
            if at <= p.filled && at + piece.len() > p.filled {
                p.data[p.filled..at + piece.len()].copy_from_slice(&piece[p.filled - at..]);
                p.filled = at + piece.len();
            }
            while let Some(i) = self.partial.iter().position(|p| p.0 == self.recv_seq && p.1.filled == p.1.data.len()) {
                let (seq, p) = self.partial.swap_remove(i);
                self.recv_seq += 1;
                let mut whole = vec![p.kind];
                whole.extend_from_slice(&(p.data.len() as u32).to_be_bytes()[1..]);
                whole.extend_from_slice(&seq.to_be_bytes());
                whole.extend_from_slice(&[0, 0, 0]);
                whole.extend_from_slice(&(p.data.len() as u32).to_be_bytes()[1..]);
                whole.extend_from_slice(&p.data);
                if self.heard(p.kind, &p.data, &whole, now).is_none() && self.state == State::Connecting {
                    self.fail(50, "a handshake message made no sense");
                }
                if self.state != State::Connecting {
                    self.partial.clear();
                    return;
                }
            }
        }
    }

    /// A whole handshake message. `None` if it cannot be read.
    fn heard(&mut self, kind: u8, body: &[u8], whole: &[u8], now: Instant) -> Option<()> {
        if self.state != State::Connecting {
            return Some(());
        }
        let step = self.step;
        // The request for our certificate may be left out.
        let step = if step == Step::RequestOrDone { if kind == CERTIFICATE_REQUEST { Step::RequestOrDone } else { Step::Done } } else { step };
        match (step, kind) {
            (Step::ClientHello, CLIENT_HELLO) => return self.client_hello(body, whole, now),
            (Step::ServerHello, HELLO_VERIFY) if !self.verified => {
                let mut r = Reader(body);
                r.take(2)?;
                self.cookie = r.run(1)?.to_vec();
                if self.cookie.is_empty() {
                    return None;
                }
                self.verified = true;
                self.transcript.clear();
                self.say_hello(now);
                return Some(());
            }
            (Step::ServerHello, SERVER_HELLO) => {
                let mut r = Reader(body);
                if r.take(2)? != VERSION {
                    self.fail(70, "the other side speaks another version of DTLS");
                    return Some(());
                }
                self.server_random.copy_from_slice(r.take(32)?);
                r.run(1)?;
                self.suite = r.u16()?;
                if !SUITES.contains(&self.suite) || r.u8()? != 0 {
                    return None;
                }
                if !r.done() {
                    let mut e = Reader(r.run(2)?);
                    while !e.done() {
                        let (kind, _) = (e.u16()?, e.run(2)?);
                        self.extended |= kind == 0x17;
                    }
                }
                self.step = Step::ServerCertificate;
            }
            (Step::ServerCertificate | Step::ClientCertificate, CERTIFICATE) => {
                let mut list = Reader(Reader(body).run(3)?);
                let first = if list.done() { &[][..] } else { list.run(3)? };
                let known = self.expected.iter().any(|(hash, want)| cert::fingerprint(hash, first).is_some_and(|got| cert::same(&got, want)));
                let key = cert::key_of(first);
                // Which key goes with which suite: an ECDSA suite needs an EC key, an RSA one an RSA key.
                let fits = match (&key, self.client) {
                    (Some(Key::Rsa(_)), true) => matches!(self.suite, 0xC02F | 0xCCA8),
                    (Some(_), true) => matches!(self.suite, 0xC02B | 0xCCA9),
                    (k, false) => k.is_some(),
                    (None, _) => false,
                };
                if first.is_empty() || !known || !fits {
                    self.fail(if known { 43 } else { 42 }, if known { "the other side's certificate has a key that cannot be used" } else { "the other side's certificate is not the one its description promised" });
                    return Some(());
                }
                self.peer_cert = first.to_vec();
                self.peer_key = key;
                self.step = if self.client { Step::ServerKey } else { Step::ClientKey };
            }
            (Step::ServerKey, SERVER_KEY) => {
                let mut r = Reader(body);
                let (kind, group, point) = (r.u8()?, r.u16()?, r.run(1)?);
                let params = &body[..4 + point.len()];
                let (scheme, sig) = (r.u16()?, r.run(2)?);
                let alg = curve(group).filter(|_| kind == 3)?;
                let signed = [&self.client_random[..], &self.server_random[..], params].concat();
                if !cert::verify(self.peer_key.as_ref()?, scheme, &signed, sig) {
                    self.fail(51, "the other side's key exchange is not signed by its certificate");
                    return Some(());
                }
                self.group = group;
                // Our half, and what the two halves come to.
                let ours = agreement::EphemeralPrivateKey::generate(alg, &ring::rand::SystemRandom::new()).ok()?;
                let public = ours.compute_public_key().ok()?.as_ref().to_vec();
                let shared = agreement::agree_ephemeral(ours, &agreement::UnparsedPublicKey::new(alg, point), |s| s.to_vec()).ok()?;
                self.master = shared;
                self.cookie = public;
                self.step = Step::RequestOrDone;
            }
            (Step::RequestOrDone, CERTIFICATE_REQUEST) => {
                self.requested = true;
                self.step = Step::Done;
            }
            (Step::Done, HELLO_DONE) => {
                self.transcript.extend_from_slice(whole);
                return self.client_answers(now);
            }
            (Step::ClientKey, CLIENT_KEY) => {
                let point = Reader(body).run(1)?;
                let ours = self.ecdh.take()?;
                let shared = agreement::agree_ephemeral(ours, &agreement::UnparsedPublicKey::new(curve(self.group)?, point), |s| s.to_vec()).ok()?;
                self.transcript.extend_from_slice(whole);
                self.make_keys(&shared)?;
                self.step = Step::Verify;
                return Some(());
            }
            (Step::Verify, CERTIFICATE_VERIFY) => {
                let mut r = Reader(body);
                let (scheme, sig) = (r.u16()?, r.run(2)?);
                if !cert::verify(self.peer_key.as_ref()?, scheme, &self.transcript, sig) {
                    self.fail(51, "the other side did not prove that the certificate is its own");
                    return Some(());
                }
                self.step = Step::Change;
            }
            (Step::Finished, FINISHED) => {
                let label: &[u8] = if self.client { b"server finished" } else { b"client finished" };
                let want = prf(&self.master, label, digest::digest(&digest::SHA256, &self.transcript).as_ref(), 12);
                if !cert::same(&want, body) {
                    self.fail(51, "the handshake was tampered with");
                    return Some(());
                }
                self.transcript.extend_from_slice(whole);
                self.step = Step::Over;
                if !self.client {
                    self.flight.clear();
                    self.flight.push((0, Sent::Change));
                    self.sealed = true;
                    let verify = prf(&self.master, b"server finished", digest::digest(&digest::SHA256, &self.transcript).as_ref(), 12);
                    let m = self.message(FINISHED, &verify);
                    self.flight.push((1, Sent::Message(m)));
                }
                self.state = State::Connected;
                if !self.client {
                    self.send_flight(now);
                }
                self.again = None;
                return Some(());
            }
            _ => return None,
        }
        self.transcript.extend_from_slice(whole);
        Some(())
    }

    // ------------------------------------------------------------ the client's part

    fn say_hello(&mut self, now: Instant) {
        let mut body = VERSION.to_vec();
        body.extend_from_slice(&self.client_random);
        body.push(0);
        body.extend_from_slice(&with_len(1, &self.cookie));
        body.extend_from_slice(&with_len(2, &SUITES.iter().flat_map(|s| s.to_be_bytes()).collect::<Vec<_>>()));
        body.extend_from_slice(&[1, 0]);
        let schemes: Vec<u8> = cert::SCHEMES.iter().flat_map(|s| s.to_be_bytes()).collect();
        let extensions = [
            extension(0xff01, &[0]),
            extension(0x17, &[]),
            extension(10, &with_len(2, &[X25519.to_be_bytes(), SECP256R1.to_be_bytes()].concat())),
            extension(11, &[1, 0]),
            extension(13, &with_len(2, &schemes)),
        ]
        .concat();
        body.extend_from_slice(&with_len(2, &extensions));
        let m = self.message(CLIENT_HELLO, &body);
        self.flight = vec![(0, Sent::Message(m))];
        self.cookie.clear();
        self.send_flight(now);
    }

    /// The server has said all it has to say: our certificate, our half of the key, the proof that
    /// the certificate is ours, and the first sealed message.
    fn client_answers(&mut self, now: Instant) -> Option<()> {
        self.flight.clear();
        if self.requested {
            let m = self.message(CERTIFICATE, &with_len(3, &with_len(3, &self.cert.der)));
            self.flight.push((0, Sent::Message(m)));
        }
        let public = std::mem::take(&mut self.cookie);
        let m = self.message(CLIENT_KEY, &with_len(1, &public));
        self.flight.push((0, Sent::Message(m)));
        let shared = std::mem::take(&mut self.master);
        self.make_keys(&shared)?;
        if self.requested {
            let sig = self.cert.sign(&self.transcript)?;
            let m = self.message(CERTIFICATE_VERIFY, &[&[4, 3][..], &with_len(2, &sig)].concat());
            self.flight.push((0, Sent::Message(m)));
        }
        self.flight.push((0, Sent::Change));
        self.sealed = true;
        let verify = prf(&self.master, b"client finished", digest::digest(&digest::SHA256, &self.transcript).as_ref(), 12);
        let m = self.message(FINISHED, &verify);
        self.flight.push((1, Sent::Message(m)));
        self.step = Step::Change;
        self.wait = FIRST_WAIT;
        self.send_flight(now);
        Some(())
    }

    // ------------------------------------------------------------ the server's part

    fn client_hello(&mut self, body: &[u8], whole: &[u8], now: Instant) -> Option<()> {
        let mut r = Reader(body);
        let version = r.take(2)?;
        if version[0] != 0xfe || version[1] > 0xfd {
            self.fail(70, "the other side speaks another version of DTLS");
            return Some(());
        }
        let random = r.take(32)?;
        r.run(1)?;
        let cookie = r.run(1)?;
        let suites: Vec<u16> = r.run(2)?.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        r.run(1)?;
        let (mut groups, mut schemes) = (vec![SECP256R1], None);
        self.renegotiation = suites.contains(&0x00ff);
        if !r.done() {
            let mut e = Reader(r.run(2)?);
            while !e.done() {
                let (kind, value) = (e.u16()?, e.run(2)?);
                let list = |v: &[u8]| Reader(v).run(2).map(|l| l.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<u16>>());
                match kind {
                    0x17 => self.extended = true,
                    0xff01 => self.renegotiation = true,
                    10 => groups = list(value)?,
                    11 => self.point_formats = true,
                    13 => schemes = Some(list(value)?),
                    _ => {}
                }
            }
        }
        if self.cookies {
            let want = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &self.secret), random);
            if !cert::same(&want.as_ref()[..16], cookie) {
                // Not yet: say it again, with this. Nothing of this hello is kept.
                let body = [&VERSION[..], &with_len(1, &want.as_ref()[..16])].concat();
                let mut m = vec![HELLO_VERIFY];
                m.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
                m.extend_from_slice(&self.send_seq.to_be_bytes());
                m.extend_from_slice(&[0, 0, 0]);
                m.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
                m.extend_from_slice(&body);
                self.send_seq += 1;
                self.flight = vec![(0, Sent::Message(m))];
                self.send_flight(now);
                self.again = None;
                return Some(());
            }
        }
        // Ours is an ECDSA certificate, so the suite has to be one for those, and the client has to
        // take what it signs.
        let suite = [0xC02B, 0xCCA9].into_iter().find(|s| suites.contains(s));
        let group = [X25519, SECP256R1].into_iter().find(|g| groups.contains(g));
        let (Some(suite), Some(group), true) = (suite, group, schemes.is_none_or(|s| s.contains(&0x0403))) else {
            self.fail(40, "the other side offers no cipher that both know");
            return Some(());
        };
        (self.suite, self.group) = (suite, group);
        self.client_random.copy_from_slice(random);
        self.transcript.extend_from_slice(whole);
        self.step = Step::ClientCertificate;
        self.flight.clear();

        let mut hello = VERSION.to_vec();
        hello.extend_from_slice(&self.server_random);
        hello.push(0);
        hello.extend_from_slice(&suite.to_be_bytes());
        hello.push(0);
        let mut extensions = Vec::new();
        if self.renegotiation {
            extensions.extend_from_slice(&extension(0xff01, &[0]));
        }
        if self.extended {
            extensions.extend_from_slice(&extension(0x17, &[]));
        }
        if self.point_formats {
            extensions.extend_from_slice(&extension(11, &[1, 0]));
        }
        if !extensions.is_empty() {
            hello.extend_from_slice(&with_len(2, &extensions));
        }
        let m = self.message(SERVER_HELLO, &hello);
        self.flight.push((0, Sent::Message(m)));
        let m = self.message(CERTIFICATE, &with_len(3, &with_len(3, &self.cert.der)));
        self.flight.push((0, Sent::Message(m)));

        let ours = agreement::EphemeralPrivateKey::generate(curve(group)?, &ring::rand::SystemRandom::new()).ok()?;
        let public = ours.compute_public_key().ok()?;
        self.ecdh = Some(ours);
        let params = [&[3][..], &group.to_be_bytes(), &with_len(1, public.as_ref())].concat();
        let sig = self.cert.sign(&[&self.client_random[..], &self.server_random[..], &params].concat())?;
        let m = self.message(SERVER_KEY, &[&params[..], &[4, 3], &with_len(2, &sig)].concat());
        self.flight.push((0, Sent::Message(m)));

        let schemes: Vec<u8> = cert::SCHEMES.iter().flat_map(|s| s.to_be_bytes()).collect();
        let m = self.message(CERTIFICATE_REQUEST, &[&[2, 64, 1][..], &with_len(2, &schemes), &[0, 0]].concat());
        self.flight.push((0, Sent::Message(m)));
        let m = self.message(HELLO_DONE, &[]);
        self.flight.push((0, Sent::Message(m)));
        self.wait = FIRST_WAIT;
        self.send_flight(now);
        Some(())
    }

    /// From what the two halves of the key exchange come to, the master secret and the keys.
    /// The transcript must end with the client's key exchange.
    fn make_keys(&mut self, shared: &[u8]) -> Option<()> {
        let randoms = [self.client_random, self.server_random].concat();
        self.master = if self.extended { prf(shared, b"extended master secret", digest::digest(&digest::SHA256, &self.transcript).as_ref(), 48) } else { prf(shared, b"master secret", &randoms, 48) };
        let chacha = matches!(self.suite, 0xCCA9 | 0xCCA8);
        let (alg, key_len, iv_len) = if chacha { (&aead::CHACHA20_POLY1305, 32, 12) } else { (&aead::AES_128_GCM, 16, 4) };
        let block = prf(&self.master, b"key expansion", &[self.server_random, self.client_random].concat(), 2 * key_len + 2 * iv_len);
        let key = |i: usize| aead::UnboundKey::new(alg, &block[i * key_len..(i + 1) * key_len]).ok().map(aead::LessSafeKey::new);
        let iv = |i: usize| block[2 * key_len + i * iv_len..2 * key_len + (i + 1) * iv_len].to_vec();
        let (c, s) = (self.client as usize, !self.client as usize);
        self.keys = Some(Keys { seal: key(s)?, open: key(c)?, seal_iv: iv(s), open_iv: iv(c), chacha });
        Some(())
    }
}

fn nonce(iv: &[u8], number: u64, chacha: bool) -> [u8; 12] {
    let mut n = [0u8; 12];
    if chacha {
        n.copy_from_slice(&iv[..12]);
        n[4..].iter_mut().zip(number.to_be_bytes()).for_each(|(a, b)| *a ^= b);
    } else {
        n[..4].copy_from_slice(&iv[..4]);
        n[4..].copy_from_slice(&number.to_be_bytes());
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let d: Vec<u8> = s.bytes().filter(|b| b.is_ascii_hexdigit()).map(|b| (b as char).to_digit(16).unwrap() as u8).collect();
        d.chunks(2).map(|p| p[0] << 4 | p[1]).collect()
    }

    fn pair() -> (Dtls, Dtls) {
        let (a, b) = (Arc::new(Certificate::generate(1_798_675_200, 30).unwrap()), Arc::new(Certificate::generate(1_798_675_200, 30).unwrap()));
        let print = |c: &Certificate| vec![("sha-256".to_string(), cert::fingerprint("sha-256", &c.der).unwrap())];
        (Dtls::new(true, a.clone(), print(&b)), Dtls::new(false, b, print(&a)))
    }

    /// Carry datagrams both ways until nobody has anything to say; `spoil` may change or drop each.
    fn carry(a: &mut Dtls, b: &mut Dtls, now: Instant, mut spoil: impl FnMut(usize, &mut Vec<u8>) -> bool) -> usize {
        let mut n = 0;
        for _ in 0..20 {
            let (from_a, from_b) = (std::mem::take(&mut a.out), std::mem::take(&mut b.out));
            if from_a.is_empty() && from_b.is_empty() {
                break;
            }
            for mut d in from_a {
                assert!(d.len() <= MTU + 64);
                n += 1;
                if spoil(n, &mut d) {
                    b.handle(&d, now);
                }
            }
            for mut d in from_b {
                n += 1;
                if spoil(n, &mut d) {
                    a.handle(&d, now);
                }
            }
        }
        n
    }

    #[test]
    fn the_prf_is_the_one_of_tls_12() {
        // The test vector for TLS 1.2 with SHA-256 that implementations are checked against.
        let out = prf(&hex("9bbe436ba940f017b17652849a71db35"), b"test label", &hex("a0ba9f936cda311827a6f796ffd5198c"), 100);
        assert_eq!(out, hex("e3f229ba727be17b8d122620557cd453c2aab21d07c3d495329b52d4e61edb5a6b301791e90d35c9c9a46b4e14baf9af0fa022f7077def17abfd3797c0564bab4fbc91666e9def9b97fce34f796789baa48082d122ee42c5a72e5a5110fff70187347b66"));
    }

    #[test]
    fn two_sides_shake_hands_and_talk() {
        for cookies in [false, true] {
            let (mut a, mut b) = pair();
            b.cookies = cookies;
            let now = Instant::now();
            b.start(now);
            a.start(now);
            assert!(!a.send(b"too early"));
            carry(&mut a, &mut b, now, |_, _| true);
            assert_eq!((a.state(), b.state()), (State::Connected, State::Connected), "{} {}", a.error, b.error);
            assert!(a.extended && b.extended);
            assert_eq!(a.peer_certificate(), &b.cert.der[..]);
            assert_eq!(a.export(b"EXTRACTOR-dtls_srtp", 60), b.export(b"EXTRACTOR-dtls_srtp", 60));
            assert!(a.send(b"from the client") && b.send(b"from the server") && b.send(&[7; 1100]));
            carry(&mut a, &mut b, now, |_, _| true);
            assert_eq!(b.inbox.pop_front().unwrap(), b"from the client");
            assert_eq!(a.inbox.pop_front().unwrap(), b"from the server");
            assert_eq!(a.inbox.pop_front().unwrap(), vec![7; 1100]);
            // A record played again is not heard twice, and one that was changed is not heard.
            a.send(b"once");
            let d = a.out.pop().unwrap();
            b.handle(&d, now);
            b.handle(&d, now);
            let mut bad = d.clone();
            *bad.last_mut().unwrap() ^= 1;
            b.handle(&bad, now);
            assert_eq!(b.inbox.len(), 1);
            b.inbox.clear();
            a.close();
            carry(&mut a, &mut b, now, |_, _| true);
            assert_eq!((a.state(), b.state()), (State::Closed, State::Closed));
            assert!(!b.send(b"too late"));
        }
    }

    #[test]
    fn lost_datagrams_are_sent_again() {
        // Each datagram of the handshake in turn is lost once.
        for lost in 1..=8 {
            let (mut a, mut b) = pair();
            let mut now = Instant::now();
            b.start(now);
            a.start(now);
            let mut dropped = false;
            for _ in 0..12 {
                carry(&mut a, &mut b, now, |n, _| {
                    let drop = n == lost && !dropped;
                    dropped |= drop;
                    !drop
                });
                now += Duration::from_secs(5);
                a.tick(now);
                b.tick(now);
            }
            assert_eq!((a.state(), b.state()), (State::Connected, State::Connected), "lost {lost}: {} {}", a.error, b.error);
            a.send(b"after all");
            carry(&mut a, &mut b, now, |_, _| true);
            assert_eq!(b.inbox.pop_front().unwrap(), b"after all");
        }
        // And when nobody is there, it gives up.
        let (mut a, _) = pair();
        let mut now = Instant::now();
        a.start(now);
        for _ in 0..20 {
            now += Duration::from_secs(5);
            a.tick(now);
        }
        assert_eq!(a.state(), State::Failed);
        assert!(a.out.len() <= TRIES as usize + 1);
    }

    #[test]
    fn a_certificate_that_was_not_promised_is_refused() {
        for wrong in [true, false] {
            let (mut a, mut b) = pair();
            if wrong {
                a.expected[0].1[0] ^= 1;
            } else {
                b.expected[0].1[5] ^= 1;
            }
            let now = Instant::now();
            b.start(now);
            a.start(now);
            carry(&mut a, &mut b, now, |_, _| true);
            assert_eq!((a.state(), b.state()), (State::Failed, State::Failed));
            assert!(a.inbox.is_empty() && b.inbox.is_empty());
        }
        // With no fingerprint to hold it to, nobody is trusted.
        let (mut a, mut b) = pair();
        a.expected.clear();
        let now = Instant::now();
        b.start(now);
        a.start(now);
        carry(&mut a, &mut b, now, |_, _| true);
        assert_eq!(a.state(), State::Failed);
    }

    #[test]
    fn what_is_changed_on_the_way_never_gets_through() {
        // Every datagram of the handshake, with every byte of it changed in turn: no panic, and
        // either the handshake fails or stalls, or (where the byte does not matter) it is not harmed.
        let (mut a0, mut b0) = pair();
        let now = Instant::now();
        b0.start(now);
        a0.start(now);
        let total = carry(&mut a0, &mut b0, now, |_, _| true);
        assert!(total >= 4);
        for which in 1..=total {
            for step in [0usize, 1, 2, 3, 5, 7, 11, 13, 17, 19] {
                let (mut a, mut b) = pair();
                b.start(now);
                a.start(now);
                carry(&mut a, &mut b, now, |n, d| {
                    if n == which {
                        let mut i = step;
                        while i < d.len() {
                            d[i] = d[i].wrapping_add(1 + step as u8);
                            i += 23;
                        }
                    }
                    true
                });
                assert!(a.inbox.is_empty() && b.inbox.is_empty());
            }
        }
        // Cut short at every length, and lengths that lie.
        let (mut a, mut b) = pair();
        b.start(now);
        a.start(now);
        let hello = a.out[0].clone();
        for n in 0..hello.len() {
            let mut c = Dtls::new(false, b.cert.clone(), Vec::new());
            c.start(now);
            c.handle(&hello[..n], now);
            assert!(c.out.is_empty(), "cut at {n}");
        }
        let mut lie = hello.clone();
        lie[14] = 0xff;
        lie[15] = 0xff;
        lie[16] = 0xff;
        b.handle(&lie, now);
        let mut huge = hello[..25].to_vec();
        huge[11] = 0;
        huge[12] = 12;
        huge[14..17].copy_from_slice(&[0x7f, 0xff, 0xff]);
        huge[19..25].copy_from_slice(&[0, 0, 0, 0, 0, 0]);
        b.handle(&huge, now);
        assert!(b.partial.is_empty() && b.out.is_empty());
        // A flood of pieces of messages that never end holds little memory.
        for seq in 0..1000u16 {
            let mut m = vec![HANDSHAKE, 0xfe, 0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 13, CLIENT_HELLO, 0, 0x7f, 0xff];
            m.extend_from_slice(&seq.to_be_bytes());
            m.extend_from_slice(&[0, 0, 0, 0, 0, 1, 9]);
            b.handle(&m, now);
        }
        assert!(b.partial.len() <= 8);
        b.handle(&hello, now);
        assert!(!b.out.is_empty());
    }
}
