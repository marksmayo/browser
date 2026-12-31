//! ICE (RFC 8445): finding a way between two peers by asking along every pair of addresses, and
//! keeping to it only for as long as the other side goes on answering (RFC 7675).
//!
//! The agent does no I/O: it is given what arrived and the time, and leaves what is to be sent in
//! `out`. It has one socket, so a pair is settled by the address at the far end alone.

use super::stun::{self, Class, Message};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    New,
    Checking,
    Connected,
    Completed,
    Disconnected,
    Failed,
    Closed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::New => "new",
            State::Checking => "checking",
            State::Connected => "connected",
            State::Completed => "completed",
            State::Disconnected => "disconnected",
            State::Failed => "failed",
            State::Closed => "closed",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Host,
    Srflx,
    Prflx,
    Relay,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Host => "host",
            Kind::Srflx => "srflx",
            Kind::Prflx => "prflx",
            Kind::Relay => "relay",
        }
    }
}

/// RFC 8445, 5.1.2.1, for the one component there is.
pub fn priority(kind: Kind, preference: u16) -> u32 {
    let kind = match kind {
        Kind::Host => 126,
        Kind::Prflx => 110,
        Kind::Srflx => 100,
        Kind::Relay => 0,
    };
    kind << 24 | (preference as u32) << 8 | 255
}

/// The pace of checks, the wait before the second try, how often the chosen pair is asked again,
/// and how long silence is put up with.
const PACE: Duration = Duration::from_millis(50);
const FIRST_WAIT: Duration = Duration::from_millis(200);
const KEEP: Duration = Duration::from_millis(2500);
const QUIET: Duration = Duration::from_secs(7);
const CONSENT: Duration = Duration::from_secs(30);
/// More far ends than this are not tried: a page may name as many as it likes.
pub const MOST_PAIRS: usize = 48;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Progress {
    Waiting,
    Asked,
    Succeeded,
    Failed,
}

struct Pair {
    remote: SocketAddr,
    priority: u32,
    progress: Progress,
    /// The last few questions asked, and whether each named the pair as the one to use.
    asked: Vec<([u8; 12], bool, Instant)>,
    tries: u32,
    next: Instant,
    since: Instant,
    /// The other side, in control, said this is the one.
    named: bool,
    answered: Option<Instant>,
}

pub struct Agent {
    ufrag: String,
    pwd: String,
    /// The name and password before the last restart: the other side may use them until it hears of it.
    before: Option<(String, String)>,
    remote: Option<(String, String)>,
    pub controlling: bool,
    tiebreaker: u64,
    pairs: Vec<Pair>,
    chosen: Option<usize>,
    /// The pair we, in control, are naming.
    naming: Option<usize>,
    state: State,
    began: Option<Instant>,
    paced: Option<Instant>,
    /// No more far ends are coming.
    pub all_told: bool,
    pub out: Vec<(SocketAddr, Vec<u8>)>,
    pub sent: u64,
    pub answers: u64,
    /// How long the last answer took, from the chosen far end.
    pub trip: Option<Duration>,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
    b
}

/// Higher ports where other services listen (those of the Fetch standard's bad ports).
const TAKEN: [u16; 18] = [1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668, 6669, 6697, 10080];

/// A check is not sent to the ports where other services listen (as other browsers do not), nor to
/// no address at all.
pub fn may_ask(addr: &SocketAddr) -> bool {
    (addr.port() >= 1024 || addr.port() == 443) && !TAKEN.contains(&addr.port()) && !addr.ip().is_unspecified() && !addr.ip().is_multicast()
}

impl Agent {
    pub fn new(ufrag: &str, pwd: &str, controlling: bool) -> Agent {
        Agent { ufrag: ufrag.into(), pwd: pwd.into(), before: None, remote: None, controlling, tiebreaker: u64::from_be_bytes(random()), pairs: Vec::new(), chosen: None, naming: None, state: State::New, began: None, paced: None, all_told: false, out: Vec::new(), sent: 0, answers: 0, trip: None }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Where to send, once a pair is chosen.
    pub fn chosen(&self) -> Option<SocketAddr> {
        self.chosen.map(|i| self.pairs[i].remote)
    }

    /// May data be sent to the chosen far end: has it said, lately enough, that it wants it?
    pub fn consents(&self, now: Instant) -> bool {
        self.chosen.and_then(|i| self.pairs[i].answered).is_some_and(|t| now.saturating_duration_since(t) < CONSENT)
    }

    /// Has this address shown that it holds the other side's password, or answered us?
    pub fn knows(&self, addr: &SocketAddr) -> bool {
        self.pairs.iter().any(|p| p.remote == *addr && (p.progress == Progress::Succeeded || p.named))
    }

    pub fn set_remote(&mut self, ufrag: &str, pwd: &str, now: Instant) {
        let new = Some((ufrag.to_string(), pwd.to_string()));
        if self.remote.is_some() && self.remote != new && self.state != State::Closed {
            // It starts over (RFC 8445, 9): every pair is asked again and one is chosen anew. The one
            // in use stays in use until then, if it still answers.
            self.naming = None;
            if !self.consents(now) {
                self.chosen = None;
            }
            for p in self.pairs.iter_mut() {
                (p.progress, p.tries, p.since, p.named) = (Progress::Waiting, 0, now, false);
                p.asked.clear();
            }
            self.began = Some(now);
        }
        self.remote = new;
        self.began.get_or_insert(now);
        self.pairs.iter_mut().for_each(|p| p.next = now);
        self.settle(now);
    }

    /// Our own name and password change: this side starts over, or answers the other's doing so.
    pub fn set_local(&mut self, ufrag: &str, pwd: &str) {
        self.before = Some((std::mem::replace(&mut self.ufrag, ufrag.into()), std::mem::replace(&mut self.pwd, pwd.into())));
    }

    pub fn add_remote(&mut self, addr: SocketAddr, priority: u32, now: Instant) {
        if self.state == State::Closed || !addr.is_ipv4() || !may_ask(&addr) || self.pairs.len() >= MOST_PAIRS || self.pairs.iter().any(|p| p.remote == addr) {
            return;
        }
        self.pairs.push(Pair { remote: addr, priority, progress: Progress::Waiting, asked: Vec::new(), tries: 0, next: now, since: now, named: false, answered: None });
    }

    pub fn close(&mut self) {
        self.state = State::Closed;
        self.pairs.clear();
        self.chosen = None;
        self.naming = None;
    }

    fn ask(&mut self, i: usize, now: Instant) {
        let Some((ufrag, pwd)) = &self.remote else { return };
        let naming = self.controlling && self.naming == Some(i);
        let id = random::<12>();
        let mut m = Message::new(stun::BINDING, Class::Request, id);
        m.put(stun::USERNAME, format!("{ufrag}:{}", self.ufrag).as_bytes());
        m.put(stun::PRIORITY, &priority(Kind::Prflx, 65535).to_be_bytes());
        m.put(if self.controlling { stun::ICE_CONTROLLING } else { stun::ICE_CONTROLLED }, &self.tiebreaker.to_be_bytes());
        if naming {
            m.put(stun::USE_CANDIDATE, &[]);
        }
        let bytes = m.write(Some(pwd.as_bytes()), true);
        let p = &mut self.pairs[i];
        p.asked.push((id, naming, now));
        if p.asked.len() > 6 {
            p.asked.remove(0);
        }
        p.tries += 1;
        if p.progress == Progress::Waiting {
            p.progress = Progress::Asked;
        }
        let chosen = self.chosen == Some(i);
        p.next = now + if chosen { KEEP } else { FIRST_WAIT * (1 << p.tries.min(4)) / 2 };
        self.out.push((p.remote, bytes));
        self.sent += 1;
    }

    fn choose(&mut self, i: usize) {
        if self.chosen != Some(i) {
            self.chosen = Some(i);
        }
    }

    /// Something that looks like STUN arrived from `from`.
    pub fn handle(&mut self, from: SocketAddr, bytes: &[u8], now: Instant) {
        if self.state == State::Closed {
            return;
        }
        let Some(read) = stun::read(bytes) else { return };
        if read.message.method != stun::BINDING || read.fingerprint == Some(false) {
            return;
        }
        match read.message.class {
            Class::Request => self.asked(from, bytes, &read, now),
            Class::Success | Class::Error => self.answered(from, bytes, &read, now),
            Class::Indication => {}
        }
        self.settle(now);
    }

    fn asked(&mut self, from: SocketAddr, bytes: &[u8], read: &stun::Read, now: Instant) {
        let m = &read.message;
        // Only who holds our password is answered: nobody else learns anything from this socket.
        let named = |ufrag: &str| m.get(stun::USERNAME).is_some_and(|u| u.strip_prefix(ufrag.as_bytes()).is_some_and(|rest| rest.first() == Some(&b':')));
        let pwd = match &self.before {
            _ if named(&self.ufrag) => self.pwd.clone(),
            Some((ufrag, pwd)) if named(ufrag) => pwd.clone(),
            _ => return,
        };
        if !read.signed_with(bytes, pwd.as_bytes()) {
            return;
        }
        let number = |kind| m.get(kind).and_then(|v| <[u8; 8]>::try_from(v).ok()).map(u64::from_be_bytes);
        let mut answer = Message::new(stun::BINDING, Class::Success, m.id);
        // Both sides think they are in control, or both that they are not (RFC 8445, 7.3.1.1).
        let clash = match (self.controlling, number(stun::ICE_CONTROLLING), number(stun::ICE_CONTROLLED)) {
            (true, Some(theirs), _) => Some(self.tiebreaker >= theirs),
            (false, _, Some(theirs)) => Some(self.tiebreaker < theirs),
            _ => None,
        };
        match clash {
            Some(true) => {
                answer.class = Class::Error;
                answer.put_error(487, "Role Conflict");
                self.out.push((from, answer.write(Some(pwd.as_bytes()), true)));
                return;
            }
            Some(false) => self.swap(now),
            None => {}
        }
        answer.put_address(stun::XOR_MAPPED_ADDRESS, from);
        self.out.push((from, answer.write(Some(pwd.as_bytes()), true)));
        let i = match self.pairs.iter().position(|p| p.remote == from) {
            Some(i) => i,
            None if self.pairs.len() < MOST_PAIRS && from.is_ipv4() => {
                let priority = m.get(stun::PRIORITY).and_then(|v| <[u8; 4]>::try_from(v).ok()).map_or(0, u32::from_be_bytes);
                self.pairs.push(Pair { remote: from, priority, progress: Progress::Waiting, asked: Vec::new(), tries: 0, next: now, since: now, named: false, answered: None });
                self.pairs.len() - 1
            }
            None => return,
        };
        let p = &mut self.pairs[i];
        // It can reach us: ask it back at once.
        if p.progress != Progress::Succeeded {
            p.progress = if p.progress == Progress::Failed { Progress::Waiting } else { p.progress };
            p.next = now;
            p.since = now;
            self.paced = None;
        }
        if !self.controlling && m.get(stun::USE_CANDIDATE).is_some() {
            p.named = true;
            if p.progress == Progress::Succeeded {
                self.choose(i);
            }
        }
    }

    fn swap(&mut self, now: Instant) {
        self.controlling = !self.controlling;
        self.naming = None;
        self.pairs.iter_mut().filter(|p| p.progress != Progress::Failed).for_each(|p| p.next = now);
    }

    fn answered(&mut self, from: SocketAddr, bytes: &[u8], read: &stun::Read, now: Instant) {
        let Some(pwd) = self.remote.as_ref().map(|r| r.1.clone()) else { return };
        let m = &read.message;
        let Some(i) = self.pairs.iter().position(|p| p.remote == from && p.asked.iter().any(|a| a.0 == m.id)) else { return };
        if !read.signed_with(bytes, pwd.as_bytes()) {
            return;
        }
        let naming = self.pairs[i].asked.iter().any(|a| a.0 == m.id && a.1);
        if m.class == Class::Error {
            if m.error() == Some(487) {
                self.pairs[i].asked.clear();
                self.swap(now);
            }
            return;
        }
        self.answers += 1;
        self.trip = self.pairs[i].asked.iter().find(|a| a.0 == m.id).map(|a| now.saturating_duration_since(a.2));
        let p = &mut self.pairs[i];
        p.progress = Progress::Succeeded;
        p.answered = Some(now);
        p.tries = 0;
        if self.controlling {
            if naming && self.naming == Some(i) {
                self.choose(i);
            } else if self.naming.is_none() {
                // The first pair that works is the one: say so in the next question.
                self.naming = Some(i);
                self.pairs[i].next = now;
                self.paced = None;
            }
        } else if p.named {
            self.choose(i);
        }
    }

    /// Send what is due. Answers when to be called again at the latest.
    pub fn tick(&mut self, now: Instant) -> Instant {
        if self.state == State::Closed {
            return now + Duration::from_secs(3600);
        }
        if self.remote.is_some() {
            // Pairs that never answered are given up, each in its time.
            for (i, p) in self.pairs.iter_mut().enumerate() {
                if p.progress == Progress::Asked && now.saturating_duration_since(p.since) > CONSENT && self.chosen != Some(i) {
                    p.progress = Progress::Failed;
                }
            }
            let due = |p: &Pair| p.progress != Progress::Failed && p.next <= now;
            if self.paced.is_none_or(|t| now.saturating_duration_since(t) >= PACE) {
                // The chosen pair first, then whoever asked us, then by rank.
                let pick = (0..self.pairs.len()).filter(|&i| due(&self.pairs[i])).max_by_key(|&i| (self.chosen == Some(i) || self.naming == Some(i), self.pairs[i].tries == 0, self.pairs[i].priority));
                if let Some(i) = pick {
                    // A pair that works and is not the one in use is asked no more.
                    if self.pairs[i].progress == Progress::Succeeded && self.chosen.is_some() && self.chosen != Some(i) && self.naming != Some(i) {
                        self.pairs[i].next = now + CONSENT;
                    } else {
                        self.ask(i, now);
                        self.paced = Some(now);
                    }
                }
            }
        }
        self.settle(now);
        let pace = self.paced.map_or(now, |t| t + PACE);
        let next = self.pairs.iter().filter(|p| p.progress != Progress::Failed).map(|p| p.next.max(pace)).min();
        next.unwrap_or(now + KEEP).min(now + KEEP).max(now + Duration::from_millis(1))
    }

    fn settle(&mut self, now: Instant) {
        if self.state == State::Closed {
            return;
        }
        self.state = match self.chosen {
            Some(i) => {
                let quiet = self.pairs[i].answered.map_or(CONSENT, |t| now.saturating_duration_since(t));
                if quiet >= CONSENT {
                    State::Failed
                } else if quiet >= QUIET {
                    State::Disconnected
                } else if self.pairs.iter().all(|p| matches!(p.progress, Progress::Succeeded | Progress::Failed)) {
                    State::Completed
                } else {
                    State::Connected
                }
            }
            None if self.remote.is_none() => State::New,
            None => {
                let none_left = self.pairs.iter().all(|p| p.progress == Progress::Failed);
                let long = self.began.is_some_and(|t| now.saturating_duration_since(t) > CONSENT);
                if none_left && (long || (self.all_told && !self.pairs.is_empty())) { State::Failed } else { State::Checking }
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    /// Carry what each says to the other, as a network without loss would.
    fn carry(a: &mut Agent, at_a: SocketAddr, b: &mut Agent, at_b: SocketAddr, now: Instant) {
        for _ in 0..8 {
            for (to, bytes) in std::mem::take(&mut a.out) {
                if to == at_b {
                    b.handle(at_a, &bytes, now);
                }
            }
            for (to, bytes) in std::mem::take(&mut b.out) {
                if to == at_a {
                    a.handle(at_b, &bytes, now);
                }
            }
        }
    }

    #[test]
    fn two_agents_find_each_other_and_keep_asking() {
        let (at_a, at_b) = (addr("10.0.0.1:5000"), addr("10.0.0.2:6000"));
        let mut a = Agent::new("aaaa", "the password of a, long", true);
        let mut b = Agent::new("bbbb", "the password of b, long", false);
        let mut now = Instant::now();
        a.set_remote("bbbb", "the password of b, long", now);
        b.set_remote("aaaa", "the password of a, long", now);
        // Only one of them knows where the other is; and it knows of a place where nobody is too.
        a.add_remote(addr("10.9.9.9:7000"), priority(Kind::Host, 65535), now);
        a.add_remote(at_b, priority(Kind::Host, 65535), now);
        assert_eq!(b.state(), State::Checking);
        for _ in 0..20 {
            a.tick(now);
            b.tick(now);
            carry(&mut a, at_a, &mut b, at_b, now);
            now += PACE;
        }
        assert_eq!((a.chosen(), b.chosen()), (Some(at_b), Some(at_a)));
        assert!(a.consents(now) && b.consents(now));
        assert_eq!(b.state(), State::Completed);
        assert_eq!(a.state(), State::Connected);
        // Silence: after a while the pair is not trusted any more.
        a.out.clear();
        b.out.clear();
        let later = now + QUIET + Duration::from_secs(1);
        a.tick(later);
        assert_eq!(a.state(), State::Disconnected);
        assert!(a.consents(later));
        let later = now + CONSENT + Duration::from_secs(1);
        a.tick(later);
        assert_eq!(a.state(), State::Failed);
        assert!(!a.consents(later));
    }

    #[test]
    fn a_side_that_starts_over_is_followed_and_may_have_moved() {
        let (at_a, at_b) = (addr("10.0.0.1:5000"), addr("10.0.0.2:6000"));
        let (mut a, mut b) = (Agent::new("aaaa", "password-of-a-is-this-long", true), Agent::new("bbbb", "password-of-b-is-this-long", false));
        let mut now = Instant::now();
        a.set_remote("bbbb", "password-of-b-is-this-long", now);
        b.set_remote("aaaa", "password-of-a-is-this-long", now);
        a.add_remote(at_b, 1, now);
        b.add_remote(at_a, 1, now);
        for _ in 0..40 {
            a.tick(now);
            b.tick(now);
            carry(&mut a, at_a, &mut b, at_b, now);
            now += Duration::from_millis(50);
        }
        assert_eq!((a.chosen(), b.chosen()), (Some(at_b), Some(at_a)));
        // A starts over. Until B has heard, both go on with what they know.
        a.set_local("cccc", "password-of-c-is-this-long");
        for _ in 0..80 {
            a.tick(now);
            b.tick(now);
            carry(&mut a, at_a, &mut b, at_b, now);
            now += Duration::from_millis(50);
            assert!(a.consents(now) && b.consents(now));
        }
        // B answers with a new name too, and from another place: that is where A sends from now on.
        let moved = addr("10.0.0.3:7000");
        b.set_local("dddd", "password-of-d-is-this-long");
        b.set_remote("cccc", "password-of-c-is-this-long", now);
        a.set_remote("dddd", "password-of-d-is-this-long", now);
        a.add_remote(moved, 1, now);
        for _ in 0..80 {
            a.tick(now);
            b.tick(now);
            carry(&mut a, at_a, &mut b, moved, now);
            now += Duration::from_millis(50);
        }
        assert_eq!((a.chosen(), b.chosen()), (Some(moved), Some(at_a)));
        assert!(a.consents(now) && b.consents(now));
    }

    #[test]
    fn both_in_control_is_settled() {
        let (at_a, at_b) = (addr("10.0.0.1:5000"), addr("10.0.0.2:6000"));
        let mut a = Agent::new("aaaa", "the password of a, long", true);
        let mut b = Agent::new("bbbb", "the password of b, long", true);
        let mut now = Instant::now();
        a.set_remote("bbbb", "the password of b, long", now);
        b.set_remote("aaaa", "the password of a, long", now);
        a.add_remote(at_b, 1, now);
        b.add_remote(at_a, 1, now);
        for _ in 0..40 {
            a.tick(now);
            b.tick(now);
            carry(&mut a, at_a, &mut b, at_b, now);
            now += PACE;
        }
        assert!(a.controlling != b.controlling);
        assert_eq!((a.chosen(), b.chosen()), (Some(at_b), Some(at_a)));
    }

    #[test]
    fn strangers_get_no_answer() {
        let mut a = Agent::new("aaaa", "the password of a, long", false);
        let now = Instant::now();
        // Not signed, signed with the wrong password, for another name: nothing comes back.
        let mut m = Message::new(stun::BINDING, Class::Request, [1; 12]);
        m.put(stun::USERNAME, b"aaaa:xxxx");
        a.handle(addr("10.0.0.9:9000"), &m.write(None, true), now);
        a.handle(addr("10.0.0.9:9000"), &m.write(Some(b"a guess"), true), now);
        let mut other = Message::new(stun::BINDING, Class::Request, [1; 12]);
        other.put(stun::USERNAME, b"aaaab:xxxx");
        a.handle(addr("10.0.0.9:9000"), &other.write(Some(b"the password of a, long"), true), now);
        assert!(a.out.is_empty() && a.chosen().is_none());
        // Rubbish of every length, and a flood of far ends.
        for n in 0..64 {
            a.handle(addr("10.0.0.9:9000"), &vec![0u8; n], now);
            a.handle(addr("10.0.0.9:9000"), &m.write(None, true)[..n.min(30)], now);
        }
        for i in 0..1000u32 {
            a.add_remote(SocketAddr::from(([10, 1, (i >> 8) as u8, i as u8], 4000)), i, now);
        }
        assert_eq!(a.pairs.len(), MOST_PAIRS);
        // Ports of other services are not asked.
        let mut c = Agent::new("cccc", "the password of c, long", true);
        c.add_remote(addr("10.0.0.3:22"), 1, now);
        c.add_remote(addr("10.0.0.3:0"), 1, now);
        c.add_remote(addr("0.0.0.0:5000"), 1, now);
        assert!(c.pairs.is_empty());
        // With no password for the other side, nothing is sent at all.
        c.add_remote(addr("10.0.0.3:5000"), 1, now);
        c.tick(now);
        assert!(c.out.is_empty());
    }
}
