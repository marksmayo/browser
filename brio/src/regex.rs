//! Regular expressions: a compiler to a small instruction set, and a matcher that backtracks.

use crate::value::Chars;

#[derive(Debug, Clone, Default)]
pub struct Set {
    /// Ranges of characters, sorted and apart.
    ranges: Vec<(u32, u32)>,
    /// The first 256 as bits.
    low: [u64; 4],
    /// Strings that a set with the flag `v` may hold, longest first.
    strings: Vec<Vec<u32>>,
}

impl Set {
    fn new(mut r: Vec<(u32, u32)>) -> Set {
        r.sort_unstable();
        let mut out: Vec<(u32, u32)> = Vec::new();
        for (a, b) in r {
            match out.last_mut() {
                Some(l) if a <= l.1.saturating_add(1) => l.1 = l.1.max(b),
                _ => out.push((a, b)),
            }
        }
        let mut low = [0u64; 4];
        for &(a, b) in &out {
            for c in a..=b.min(255) {
                low[c as usize >> 6] |= 1 << (c & 63);
            }
        }
        Set { ranges: out, low, strings: Vec::new() }
    }
    #[inline]
    fn has(&self, c: u32) -> bool {
        if c < 256 {
            return self.low[c as usize >> 6] >> (c & 63) & 1 == 1;
        }
        let i = self.ranges.partition_point(|r| r.1 < c);
        i < self.ranges.len() && self.ranges[i].0 <= c
    }
    fn invert(&self) -> Set {
        let mut out = Vec::new();
        let mut at = 0;
        for &(a, b) in &self.ranges {
            if a > at {
                out.push((at, a - 1));
            }
            at = b + 1;
        }
        if at <= 0x10ffff {
            out.push((at, 0x10ffff));
        }
        Set::new(out)
    }
    fn minus(&self, o: &Set) -> Set {
        // Neither in the inverse of this nor in the other.
        let mut r = self.invert().ranges;
        r.extend(&o.ranges);
        let mut s = Set::new(r).invert();
        s.strings = self.strings.iter().filter(|x| !o.strings.contains(x)).cloned().collect();
        s
    }
    fn both(&self, o: &Set) -> Set {
        let mut s = self.minus(&o.invert());
        s.strings = self.strings.iter().filter(|x| o.strings.contains(x)).cloned().collect();
        s
    }
}

#[derive(Debug, Clone)]
enum Node {
    Empty,
    Char(u32),
    Any,
    Set(Box<Set>),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Group(Box<Node>, u32),
    /// Node, least, most, greedy, the groups inside.
    Repeat(Box<Node>, u32, u32, bool, (u32, u32)),
    Start,
    End,
    Word(bool),
    Look(Box<Node>, bool, bool),
    Back(u32),
    NamedBack(Vec<u16>),
    /// Something with other flags: ignore case, multiline, dot matches all.
    Flags(Box<Node>, Flags),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Flags {
    i: bool,
    m: bool,
    s: bool,
}

#[derive(Debug, Clone)]
enum Op {
    Char(u32),
    CharI(u32),
    Any,
    All,
    Set(u32),
    SetI(u32),
    Jump(u32),
    /// Go on, and come back to try the other.
    Split(u32),
    /// The other first.
    SplitLast(u32),
    Save(u32),
    /// Forget the groups in a range.
    Clear(u32, u32),
    Start,
    StartLine,
    End,
    EndLine,
    Word(bool),
    WordI(bool),
    /// A look ahead or behind: what follows until its `Match`, and where to go on.
    Look(bool, u32),
    Back(Vec<u32>),
    BackI(Vec<u32>),
    /// Counters for repetition: set, and loop while there is reason to.
    Zero(u32),
    Mark(u32),
    /// Counter, least, most, greedy, body.
    Again(u32, u32, u32, bool, u32),
    /// Any number of characters from a set, without a stack entry for each: set, least, most, greedy.
    Run(u32, u32, u32, bool),
    /// Read backwards from here on, or forwards again.
    Back2(bool),
    Match,
}

pub struct Program {
    ops: Vec<Op>,
    sets: Vec<Set>,
    pub groups: u32,
    counters: u32,
    /// Names of groups and their numbers, in order.
    pub names: Vec<(Vec<u16>, Vec<u32>)>,
    unicode: bool,
    /// What a match can start with, if that is known.
    first: Option<Set>,
    /// The one character that it has to start with.
    lead: Option<u32>,
    /// Text that is somewhere in every match.
    must: Vec<u32>,
    /// Matches only at the very start.
    anchored: bool,
    /// Room for the way back, kept from the last match.
    spare: std::cell::Cell<Vec<Undo>>,
}

struct Parser<'a> {
    s: &'a [u16],
    at: usize,
    unicode: bool,
    sets: bool,
    flags: Flags,
    groups: u32,
    /// Names, numbers and the alternatives that they are in.
    names: Vec<(Vec<u16>, u32, Vec<(u32, u32)>)>,
    has_names: bool,
    path: Vec<(u32, u32)>,
    alts: u32,
    total: u32,
    depth: u32,
}

type P<T> = Result<T, String>;

fn word_set() -> Vec<(u32, u32)> {
    vec![(48, 57), (65, 90), (95, 95), (97, 122)]
}
fn space_set() -> Vec<(u32, u32)> {
    vec![(9, 13), (32, 32), (160, 160), (0x1680, 0x1680), (0x2000, 0x200a), (0x2028, 0x2029), (0x202f, 0x202f), (0x205f, 0x205f), (0x3000, 0x3000), (0xfeff, 0xfeff)]
}

/// The one form that letters are compared in when case does not count.
pub fn fold(c: u32, unicode: bool) -> u32 {
    if c < 128 {
        if unicode {
            return if (65..=90).contains(&c) { c + 32 } else { c };
        }
        return if (97..=122).contains(&c) { c - 32 } else { c };
    }
    let Some(ch) = char::from_u32(c) else { return c };
    if unicode {
        // Simple case folding: through upper case to lower, one character each.
        match c {
            0x17f => return 's' as u32,
            0x212a => return 'k' as u32,
            0x1e9e => return 0xdf,
            0x130 | 0x131 => return c,
            0x2126 => return 0x3c9,
            0x212b => return 0xe5,
            _ => {}
        }
        let mut u = ch.to_uppercase();
        let up = match (u.next(), u.next()) {
            (Some(u), None) => u,
            _ => ch,
        };
        let mut l = up.to_lowercase();
        return match (l.next(), l.next()) {
            (Some(l), None) => l as u32,
            _ => c,
        };
    }
    let mut u = ch.to_uppercase();
    match (u.next(), u.next()) {
        (Some(u), None) if u as u32 >= 128 && (u as u32) < 0x10000 => u as u32,
        _ => c,
    }
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u16> {
        self.s.get(self.at).copied()
    }
    fn is(&self, c: char) -> bool {
        self.peek() == Some(c as u16)
    }
    fn ahead(&self, t: &str) -> bool {
        t.encode_utf16().enumerate().all(|(i, c)| self.s.get(self.at + i) == Some(&c))
    }
    fn eat(&mut self, t: &str) -> bool {
        let y = self.ahead(t);
        if y {
            self.at += t.len();
        }
        y
    }
    /// The next character, a pair of surrogates as one if the pattern is of Unicode.
    fn next(&mut self) -> Option<u32> {
        let c = self.peek()? as u32;
        self.at += 1;
        if self.unicode && (0xd800..0xdc00).contains(&c) {
            if let Some(d) = self.peek().filter(|d| (0xdc00..0xe000).contains(d)) {
                self.at += 1;
                return Some(0x10000 + ((c - 0xd800) << 10) + (d as u32 - 0xdc00));
            }
        }
        Some(c)
    }

    /// Count the groups, and see whether any has a name.
    fn scan(&mut self) {
        let (mut i, mut class) = (0, false);
        while i < self.s.len() {
            match self.s[i] as u8 as char {
                _ if self.s[i] > 127 => {}
                '\\' => i += 1,
                '[' => class = true,
                ']' => class = false,
                '(' if !class => {
                    if self.s.get(i + 1) != Some(&63) {
                        self.total += 1;
                    } else if self.s.get(i + 2) == Some(&60) && !matches!(self.s.get(i + 3), Some(&33 | &61)) {
                        self.total += 1;
                        self.has_names = true;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn alternatives(&mut self) -> P<Node> {
        self.depth += 1;
        if self.depth > 400 {
            return Err("Regular expression too large".into());
        }
        let id = self.alts;
        self.alts += 1;
        let mut out = Vec::new();
        loop {
            self.path.push((id, out.len() as u32));
            let s = self.sequence();
            self.path.pop();
            out.push(s?);
            if !self.eat("|") {
                break;
            }
        }
        self.depth -= 1;
        Ok(if out.len() == 1 { out.pop().unwrap() } else { Node::Alt(out) })
    }

    fn sequence(&mut self) -> P<Node> {
        let mut out = Vec::new();
        while let Some(c) = self.peek() {
            if c == b'|' as u16 || c == b')' as u16 {
                break;
            }
            let first = self.groups;
            let (node, repeats) = self.term()?;
            let after = self.at;
            match self.quantifier()? {
                Some((lo, hi, greedy)) => {
                    if !repeats {
                        return Err("Nothing to repeat".into());
                    }
                    let _ = after;
                    out.push(Node::Repeat(Box::new(node), lo, hi, greedy, (first, self.groups)));
                }
                None => out.push(node),
            }
        }
        Ok(match out.len() {
            0 => Node::Empty,
            1 => out.pop().unwrap(),
            _ => Node::Seq(out),
        })
    }

    fn quantifier(&mut self) -> P<Option<(u32, u32, bool)>> {
        let (lo, hi) = if self.eat("*") {
            (0, u32::MAX)
        } else if self.eat("+") {
            (1, u32::MAX)
        } else if self.eat("?") {
            (0, 1)
        } else if self.is('{') {
            let at = self.at;
            match self.braces() {
                Some(r) => {
                    if r.0 > r.1 {
                        return Err("numbers out of order in {} quantifier".into());
                    }
                    r
                }
                None if self.unicode => return Err("Incomplete quantifier".into()),
                None => {
                    self.at = at;
                    return Ok(None);
                }
            }
        } else {
            return Ok(None);
        };
        Ok(Some((lo, hi, !self.eat("?"))))
    }
    fn number(&mut self) -> Option<u32> {
        let from = self.at;
        let mut n = 0u64;
        while let Some(d) = self.peek().filter(|c| (48..58).contains(c)) {
            n = (n * 10 + d as u64 - 48).min(u32::MAX as u64 - 1);
            self.at += 1;
        }
        (self.at > from).then_some(n as u32)
    }
    fn braces(&mut self) -> Option<(u32, u32)> {
        self.at += 1;
        let lo = self.number()?;
        let mut hi = lo;
        if self.eat(",") {
            hi = self.number().unwrap_or(u32::MAX);
        }
        self.eat("}").then_some((lo, hi))
    }

    /// One thing, and whether it may be repeated.
    fn term(&mut self) -> P<(Node, bool)> {
        let c = self.next().unwrap();
        let ch = char::from_u32(c).unwrap_or('\0');
        Ok(match ch {
            '^' => (Node::Start, false),
            '$' => (Node::End, false),
            '(' => return self.group(),
            '.' => (Node::Any, true),
            '[' => (self.class()?, true),
            '\\' => return self.escape(),
            '*' | '+' | '?' => return Err("Nothing to repeat".into()),
            '{' if self.unicode => return Err("Nothing to repeat".into()),
            '{' => {
                self.at -= 1;
                if self.braces().is_some() {
                    return Err("Nothing to repeat".into());
                }
                self.at = self.s[..self.at].iter().rposition(|&x| x == 123).unwrap() + 1;
                (Node::Char(c), true)
            }
            ']' | '}' if self.unicode => return Err("Lone quantifier brackets".into()),
            _ => (Node::Char(c), true),
        })
    }

    fn group(&mut self) -> P<(Node, bool)> {
        let close = |p: &mut Self, n: Node| if p.eat(")") { Ok(n) } else { Err("Unterminated group".to_string()) };
        if self.eat("?:") {
            let n = self.alternatives()?;
            return Ok((close(self, n)?, true));
        }
        for (t, ahead, not) in [("?=", true, false), ("?!", true, true), ("?<=", false, false), ("?<!", false, true)] {
            if self.eat(t) {
                let n = self.alternatives()?;
                let n = close(self, n)?;
                return Ok((Node::Look(Box::new(n), !ahead, not), ahead && !self.unicode));
            }
        }
        if self.is('?') && !self.ahead("?<") {
            // Flags for a part of the pattern.
            self.at += 1;
            let old = self.flags;
            let (mut on, mut seen) = (true, Vec::new());
            let mut any = false;
            loop {
                let c = self.next().and_then(char::from_u32);
                match c {
                    Some(':') => break,
                    Some('-') if on => on = false,
                    Some(c @ ('i' | 'm' | 's')) if !seen.contains(&c) => {
                        seen.push(c);
                        any = true;
                        match c {
                            'i' => self.flags.i = on,
                            'm' => self.flags.m = on,
                            _ => self.flags.s = on,
                        }
                    }
                    _ => return Err("Invalid group".into()),
                }
            }
            if !any {
                return Err("Invalid group".into());
            }
            let f = self.flags;
            let n = self.alternatives()?;
            self.flags = old;
            let n = close(self, n)?;
            return Ok((Node::Flags(Box::new(n), f), true));
        }
        self.groups += 1;
        let i = self.groups;
        if self.eat("?<") {
            let name = self.name()?;
            for (n, _, path) in &self.names {
                // The same name twice only where just one of them can take part.
                if *n == name && !path.iter().any(|p| self.path.iter().any(|q| p.0 == q.0 && p.1 != q.1)) {
                    return Err("Duplicate capture group name".into());
                }
            }
            self.names.push((name, i, self.path.clone()));
        }
        let n = self.alternatives()?;
        Ok((Node::Group(Box::new(close(self, n)?), i), true))
    }

    /// The name of a group, up to the closing bracket.
    fn name(&mut self) -> P<Vec<u16>> {
        let bad = || "Invalid capture group name".to_string();
        let was = std::mem::replace(&mut self.unicode, true);
        let mut out = Vec::new();
        loop {
            let mut c = self.next().ok_or_else(bad)?;
            if c == b'>' as u32 {
                break;
            }
            if c == b'\\' as u32 {
                if !self.eat("u") {
                    return Err(bad());
                }
                c = self.unicode_escape().ok_or_else(bad)?;
            }
            let ch = char::from_u32(c).ok_or_else(bad)?;
            if !(ch == '$' || ch == '_' || ch.is_alphabetic() || (!out.is_empty() && (ch.is_alphanumeric() || matches!(c, 0x200c | 0x200d)))) {
                return Err(bad());
            }
            crate::lexer::push_cp(&mut out, c);
        }
        self.unicode = was;
        if out.is_empty() { Err(bad()) } else { Ok(out) }
    }

    fn hex(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for i in 0..n {
            v = v * 16 + char::from_u32(*self.s.get(self.at + i)? as u32)?.to_digit(16)?;
        }
        self.at += n;
        Some(v)
    }
    /// After `\u`.
    fn unicode_escape(&mut self) -> Option<u32> {
        if self.unicode && self.eat("{") {
            let mut v = 0u32;
            let from = self.at;
            while !self.eat("}") {
                v = v * 16 + char::from_u32(self.peek()? as u32)?.to_digit(16)?;
                if v > 0x10ffff {
                    return None;
                }
                self.at += 1;
            }
            return (self.at > from + 1).then_some(v);
        }
        let c = self.hex(4)?;
        if self.unicode && (0xd800..0xdc00).contains(&c) && self.ahead("\\u") {
            let at = self.at;
            self.at += 2;
            if let Some(d) = self.hex(4).filter(|d| (0xdc00..0xe000).contains(d)) {
                return Some(0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00));
            }
            self.at = at;
        }
        Some(c)
    }

    fn escape(&mut self) -> P<(Node, bool)> {
        let Some(c) = self.peek() else { return Err("\\ at end of pattern".into()) };
        let ch = char::from_u32(c as u32).unwrap_or('\0');
        match ch {
            'b' | 'B' => {
                self.at += 1;
                return Ok((Node::Word(ch == 'b'), false));
            }
            '1'..='9' => {
                let at = self.at;
                let n = self.number().unwrap();
                if n <= self.total {
                    return Ok((Node::Back(n), true));
                }
                if self.unicode {
                    return Err("Invalid escape".into());
                }
                self.at = at;
            }
            'k' if self.unicode || self.has_names => {
                self.at += 1;
                if !self.eat("<") {
                    return Err("Invalid named reference".into());
                }
                return Ok((Node::NamedBack(self.name()?), true));
            }
            _ => {}
        }
        if let Some(s) = self.class_escape()? {
            return Ok((Node::Set(Box::new(s)), true));
        }
        Ok((Node::Char(self.char_escape(false)?), true))
    }

    /// `\d` and the like, if that is next.
    fn class_escape(&mut self) -> P<Option<Set>> {
        let ch = self.peek().and_then(|c| char::from_u32(c as u32)).unwrap_or('\0');
        let s = match ch {
            'd' | 'D' => vec![(48, 57)],
            's' | 'S' => space_set(),
            'w' | 'W' => {
                let mut w = word_set();
                if self.flags.i && self.unicode {
                    w.extend([(0x17f, 0x17f), (0x212a, 0x212a)]);
                }
                w
            }
            'p' | 'P' if self.unicode => {
                self.at += 1;
                if !self.eat("{") {
                    return Err("Invalid property name".into());
                }
                let from = self.at;
                while self.peek().is_some_and(|c| c != 125) {
                    self.at += 1;
                }
                let name = String::from_utf16_lossy(&self.s[from..self.at]);
                if !self.eat("}") {
                    return Err("Invalid property name".into());
                }
                let s = property(&name, self.sets && ch == 'p').ok_or("Invalid property name")?;
                return Ok(Some(if ch == 'P' { s.invert() } else { s }));
            }
            _ => return Ok(None),
        };
        self.at += 1;
        let s = Set::new(s);
        Ok(Some(if ch.is_ascii_uppercase() { s.invert() } else { s }))
    }

    /// One character written with a backslash.
    fn char_escape(&mut self, class: bool) -> P<u32> {
        let bad = || "Invalid escape".to_string();
        let c = self.next().ok_or("\\ at end of pattern")?;
        let ch = char::from_u32(c).unwrap_or('\0');
        Ok(match ch {
            't' => 9,
            'n' => 10,
            'v' => 11,
            'f' => 12,
            'r' => 13,
            'b' if class => 8,
            '-' if class && self.unicode => c,
            'c' => {
                let l = self.peek().and_then(|c| char::from_u32(c as u32)).unwrap_or('\0');
                if l.is_ascii_alphabetic() || (class && !self.unicode && (l.is_ascii_digit() || l == '_')) {
                    self.at += 1;
                    l as u32 % 32
                } else if self.unicode {
                    return Err(bad());
                } else {
                    // Just a backslash.
                    self.at -= 1;
                    92
                }
            }
            '0' if !self.peek().is_some_and(|c| (48..58).contains(&c)) => 0,
            '0'..='7' if !self.unicode => {
                let mut v = c - 48;
                for _ in 0..2 {
                    match self.peek().filter(|c| (48..56).contains(c)) {
                        Some(d) if v * 8 + (d as u32 - 48) < 256 => {
                            v = v * 8 + d as u32 - 48;
                            self.at += 1;
                        }
                        _ => break,
                    }
                }
                v
            }
            'x' => match self.hex(2) {
                Some(v) => v,
                None if self.unicode => return Err(bad()),
                None => c,
            },
            'u' => match self.unicode_escape() {
                Some(v) => v,
                None if self.unicode => return Err("Invalid Unicode escape".into()),
                None => c,
            },
            _ if self.unicode && !matches!(ch, '^' | '$' | '\\' | '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '/') && !(self.sets && class && "&-!#%,:;<=>@`~".contains(ch)) => return Err(bad()),
            'k' if self.has_names => return Err(bad()),
            _ => c,
        })
    }

    /// Letters in both cases, if case does not count.
    fn class(&mut self) -> P<Node> {
        let not = self.eat("^");
        let s = if self.sets { self.class_sets()? } else { self.class_plain()? };
        if not && !s.strings.is_empty() {
            return Err("Negated character class may contain strings".into());
        }
        if not && self.flags.i {
            // Folded first, or a letter and its other case would undo each other.
            let u = self.unicode;
            return Ok(Node::Set(Box::new(Set::new(folded(&s, u)).invert())));
        }
        Ok(Node::Set(Box::new(if not { s.invert() } else { s })))
    }
    fn class_plain(&mut self) -> P<Set> {
        let mut r = Vec::new();
        loop {
            if self.eat("]") {
                return Ok(Set::new(r));
            }
            let one = self.class_atom()?;
            if self.is('-') && self.s.get(self.at + 1).is_some_and(|&c| c != 93) {
                self.at += 1;
                let two = self.class_atom()?;
                match (one, two) {
                    (Ok(a), Ok(b)) => {
                        if a > b {
                            return Err("Range out of order in character class".into());
                        }
                        r.push((a, b));
                    }
                    _ if self.unicode => return Err("Invalid character class".into()),
                    (a, b) => {
                        r.push((45, 45));
                        for x in [a, b] {
                            match x {
                                Ok(c) => r.push((c, c)),
                                Err(s) => r.extend(s.ranges),
                            }
                        }
                    }
                }
                continue;
            }
            match one {
                Ok(c) => r.push((c, c)),
                Err(s) => r.extend(s.ranges),
            }
        }
    }
    /// A character, or a set as the error.
    #[allow(clippy::result_large_err)]
    fn class_atom(&mut self) -> P<Result<u32, Set>> {
        let Some(c) = self.next() else { return Err("Unterminated character class".into()) };
        if c != 92 {
            return Ok(Ok(c));
        }
        if self.peek().is_none() {
            return Err("\\ at end of pattern".into());
        }
        if let Some(s) = self.class_escape()? {
            return Ok(Err(s));
        }
        self.char_escape(true).map(Ok)
    }

    /// With the flag `v`: nested sets, `--` and `&&`.
    fn class_sets(&mut self) -> P<Set> {
        let mut acc: Option<Set> = None;
        let (mut op, mut parts) = (0, 0);
        loop {
            if self.eat("]") {
                return if op == 0 || acc.is_none() { Ok(acc.unwrap_or_default()) } else { Ok(acc.unwrap()) };
            }
            // What is between two operators is one thing, and the operators are all the same.
            let next = if acc.is_none() { 0 } else if self.eat("--") { 1 } else if self.eat("&&") { 2 } else { 0 };
            if parts > 0 && next != op && (parts > 1 || op != 0) || next != 0 && self.is(']') {
                return Err("Invalid set operation in character class".into());
            }
            op = next;
            let from = self.at;
            let x = self.set_operand(op == 0)?;
            parts += 1;
            // A range is not one thing.
            if x.strings.is_empty() && self.s[from] != b'[' as u16 && x.ranges.len() == 1 && x.ranges[0].0 < x.ranges[0].1 && self.s[from..self.at].contains(&(b'-' as u16)) && self.s[from] != b'\\' as u16 {
                parts += 1;
            }
            acc = Some(match (acc, op) {
                (None, _) => x,
                (Some(a), 0) => {
                    let mut r = a.ranges;
                    r.extend(x.ranges);
                    let mut s = Set::new(r);
                    s.strings = a.strings;
                    s.strings.extend(x.strings);
                    s
                }
                (Some(a), 1) => a.minus(&x),
                (Some(a), _) => a.both(&x),
            });
        }
    }
    fn set_operand(&mut self, ranges: bool) -> P<Set> {
        if self.eat("[") {
            let not = self.eat("^");
            let s = self.class_sets()?;
            return Ok(if not { s.invert() } else { s });
        }
        if self.eat("\\q{") {
            let (mut one, mut strings) = (Vec::new(), Vec::new());
            let mut now = Vec::new();
            loop {
                let end = self.eat("}");
                if end || self.eat("|") {
                    let s = std::mem::take(&mut now);
                    if s.len() == 1 { one.push((s[0], s[0])) } else { strings.push(s) }
                    if end {
                        break;
                    }
                    continue;
                }
                match self.class_atom()? {
                    Ok(c) => now.push(c),
                    Err(_) => return Err("Invalid escape".into()),
                }
            }
            let mut s = Set::new(one);
            s.strings = strings;
            return Ok(s);
        }
        if let Some(c) = self.peek().and_then(|c| char::from_u32(c as u32)) {
            let twice = self.s.get(self.at + 1) == Some(&(c as u16));
            if matches!(c, '(' | ')' | '{' | '}' | '/' | '-' | '|') || (twice && "&!#$%*+,.:;<=>?@^`~".contains(c)) {
                return Err("Invalid character in character class".into());
            }
        }
        match self.class_atom()? {
            Err(s) => Ok(s),
            Ok(a) => {
                if ranges && self.is('-') && !self.ahead("--") {
                    self.at += 1;
                    return match self.class_atom()? {
                        Ok(b) if a <= b => Ok(Set::new(vec![(a, b)])),
                        Ok(_) => Err("Range out of order in character class".into()),
                        Err(_) => Err("Invalid character class".into()),
                    };
                }
                Ok(Set::new(vec![(a, a)]))
            }
        }
    }
}

/// A set with all other cases of its letters. What folds alike is found by trying: only the
/// blocks of scripts that have cases matter.
fn folded(s: &Set, unicode: bool) -> Vec<(u32, u32)> {
    let mut out = s.ranges.clone();
    if s.ranges.first() == Some(&(0, 0x10ffff)) {
        return out;
    }
    let ascii_only = s.ranges.iter().all(|r| r.1 < 128);
    let mut try_ = |from: u32, to: u32, want: &crate::atoms::QuickSet<u32>| {
        for c in from..=to {
            if want.contains(&fold(c, unicode)) {
                out.push((c, c));
            }
        }
    };
    let mut want = crate::atoms::QuickSet::default();
    for &(a, b) in &s.ranges {
        for (x, y) in [(0, 0x588), (0x10a0, 0x1fff), (0x2100, 0x218f), (0x24b0, 0x24ef), (0x2c00, 0x2dff), (0xa640, 0xabff), (0xfb00, 0xfb06), (0xff21, 0xff5a), (0x10400, 0x105ff), (0x10c80, 0x10cff), (0x118a0, 0x118df), (0x16e40, 0x16e7f), (0x1e900, 0x1e943)] {
            for c in a.max(x)..=b.min(y) {
                want.insert(fold(c, unicode));
            }
        }
    }
    if want.is_empty() {
        return out;
    }
    if ascii_only {
        try_(0, 127, &want);
        if unicode {
            try_(0x17f, 0x17f, &want);
            try_(0x212a, 0x212a, &want);
        }
        return out;
    }
    for (x, y) in [(0, 0x588), (0x10a0, 0x1fff), (0x2100, 0x218f), (0x24b0, 0x24ef), (0x2c00, 0x2dff), (0xa640, 0xabff), (0xff21, 0xff5a), (0x10400, 0x105ff), (0x10c80, 0x10cff), (0x118a0, 0x118df), (0x16e40, 0x16e7f), (0x1e900, 0x1e943)] {
        try_(x, y, &want);
    }
    out
}

/// The properties of the Unicode standard, made by `tools/props.py`.
static PROPS: &str = include_str!("props.txt");

fn set_of(ranges: &str) -> Vec<(u32, u32)> {
    let n = |s: &str| u32::from_str_radix(s, 36).unwrap();
    let mut end = 0;
    ranges
        .split(',')
        .map(|r| {
            let (a, b) = r.split_once(' ').map_or((r, 0), |(a, b)| (a, n(b)));
            let from = end + n(a);
            end = from + b;
            (from, end)
        })
        .collect()
}
/// The ranges of the lines of a kind that have the name.
fn lines(kind: &str, name: &str) -> Option<&'static str> {
    PROPS.lines().find_map(|l| {
        let (head, rest) = l.split_once('|')?;
        let mut names = head.split(' ');
        (names.next() == Some(kind) && names.any(|n| n == name)).then_some(rest)
    })
}

/// May the character start a name, or go on with one? For those beyond ASCII.
pub fn in_name(c: u32, start: bool) -> bool {
    static SETS: std::sync::OnceLock<[Vec<(u32, u32)>; 2]> = std::sync::OnceLock::new();
    let sets = SETS.get_or_init(|| ["ID_Continue", "ID_Start"].map(|n| lines("b", n).map(set_of).unwrap_or_default()));
    let set = &sets[start as usize];
    set.partition_point(|r| r.0 <= c).checked_sub(1).is_some_and(|i| c <= set[i].1)
}

/// A Unicode property as a set. `strings`: those of strings are allowed.
fn property(name: &str, strings: bool) -> Option<Set> {
    if name.contains(' ') {
        return None;
    }
    let one = |kind: &str, name: &str| lines(kind, name).map(|l| Set::new(set_of(l)));
    if let Some((key, value)) = name.split_once('=') {
        return match key {
            "Script" | "sc" => one("s", value),
            "Script_Extensions" | "scx" => one("x", value).or_else(|| one("s", value)),
            "General_Category" | "gc" => category(value),
            _ => None,
        };
    }
    match name {
        "Any" => return Some(Set::new(vec![(0, 0x10ffff)])),
        "ASCII" => return Some(Set::new(vec![(0, 127)])),
        "Assigned" => return category("Cn").map(|s| s.invert()),
        _ => {}
    }
    if let Some(s) = category(name).or_else(|| one("b", name)) {
        return Some(s);
    }
    if !strings {
        return None;
    }
    let all = ["Basic_Emoji", "Emoji_Keycap_Sequence", "RGI_Modifier_Sequence", "RGI_Flag_Sequence", "RGI_Emoji_Modifier_Sequence", "RGI_Emoji_Flag_Sequence", "RGI_Emoji_Tag_Sequence", "RGI_Emoji_ZWJ_Sequence"];
    let names: &[&str] = if name == "RGI_Emoji" { &all } else { &[name] };
    let (mut chars, mut long) = (Vec::new(), Vec::new());
    for l in names.iter().filter_map(|n| lines("e", n)) {
        for s in l.split(',') {
            let s: Vec<u32> = s.split(' ').map(|c| u32::from_str_radix(c, 36).unwrap()).collect();
            if s.len() == 1 { chars.push((s[0], s[0])) } else { long.push(s) }
        }
    }
    if chars.is_empty() && long.is_empty() {
        return None;
    }
    let mut s = Set::new(chars);
    s.strings = long;
    Some(s)
}
fn category(name: &str) -> Option<Set> {
    let parts: &[&str] = match name {
        "L" | "Letter" => &["Lu", "Ll", "Lt", "Lm", "Lo"],
        "LC" | "Cased_Letter" => &["Lu", "Ll", "Lt"],
        "M" | "Mark" | "Combining_Mark" => &["Mn", "Mc", "Me"],
        "N" | "Number" => &["Nd", "Nl", "No"],
        "P" | "Punctuation" | "punct" => &["Pc", "Pd", "Ps", "Pe", "Pi", "Pf", "Po"],
        "S" | "Symbol" => &["Sm", "Sc", "Sk", "So"],
        "Z" | "Separator" => &["Zs", "Zl", "Zp"],
        "C" | "Other" => &["Cc", "Cf", "Cs", "Co", "Cn"],
        _ => return lines("g", name).map(|l| Set::new(set_of(l))),
    };
    Some(Set::new(parts.iter().filter_map(|p| lines("g", p)).flat_map(set_of).collect()))
}

/// Find the longest text that every match has in it. `run` is the text just before.
fn required(n: &Node, f: Flags, run: &mut Vec<u32>, best: &mut Vec<u32>) {
    let mut end = |run: &mut Vec<u32>| {
        let r = std::mem::take(run);
        if r.len() > best.len() {
            *best = r;
        }
    };
    match n {
        // Pairs may be read as one or as two.
        Node::Char(c) if !f.i && *c < 0xd800 => run.push(*c),
        Node::Seq(l) => l.iter().for_each(|n| required(n, f, run, best)),
        Node::Group(n, _) => required(n, f, run, best),
        Node::Flags(n, f) => required(n, *f, run, best),
        Node::Repeat(n, lo, ..) if *lo > 0 => {
            end(run);
            required(n, f, run, best);
            let r = std::mem::take(run);
            if r.len() > best.len() {
                *best = r;
            }
        }
        Node::Empty | Node::Start | Node::End | Node::Word(_) => {}
        _ => end(run),
    }
}
fn anchored(n: &Node, f: Flags) -> bool {
    match n {
        Node::Start => !f.m,
        Node::Seq(l) => l.first().is_some_and(|n| anchored(n, f)),
        Node::Alt(l) => l.iter().all(|n| anchored(n, f)),
        Node::Group(n, _) => anchored(n, f),
        Node::Flags(n, f) => anchored(n, *f),
        _ => false,
    }
}

struct Compiler {
    ops: Vec<Op>,
    sets: Vec<Set>,
    counters: u32,
    flags: Flags,
    unicode: bool,
    names: Vec<(Vec<u16>, Vec<u32>)>,
    back: bool,
}

impl Compiler {
    fn emit(&mut self, op: Op) -> usize {
        self.ops.push(op);
        self.ops.len() - 1
    }
    fn set(&mut self, s: Set) -> u32 {
        self.sets.push(s);
        self.sets.len() as u32 - 1
    }
    /// The set that a single character of the text has to be in, if the node is that simple.
    fn single(&self, n: &Node) -> Option<Set> {
        Some(match n {
            Node::Char(c) if !self.flags.i => Set::new(vec![(*c, *c)]),
            Node::Char(c) => Set::new(folded(&Set::new(vec![(*c, *c)]), self.unicode)),
            Node::Any if self.flags.s => Set::new(vec![(0, 0x10ffff)]),
            Node::Any => Set::new(vec![(0, 9), (11, 12), (14, 0x2027), (0x202a, 0x10ffff)]),
            Node::Set(s) if s.strings.is_empty() => if self.flags.i { Set::new(folded(s, self.unicode)) } else { (**s).clone() },
            _ => return None,
        })
    }
    fn node(&mut self, n: &Node) -> P<()> {
        if self.ops.len() > 1 << 20 {
            return Err("Regular expression too large".into());
        }
        match n {
            Node::Empty => {}
            Node::Char(c) => {
                if self.flags.i && *c < 128 && !self.unicode {
                    if (*c as u8).is_ascii_alphabetic() {
                        let l = *c | 32;
                        let i = self.set(Set::new(vec![(l, l), (l - 32, l - 32)]));
                        self.emit(Op::Set(i));
                    } else {
                        self.emit(Op::Char(*c));
                    }
                } else if self.flags.i {
                    let f = fold(*c, self.unicode);
                    self.emit(Op::CharI(f));
                } else {
                    self.emit(Op::Char(*c));
                }
            }
            Node::Any => {
                self.emit(if self.flags.s { Op::All } else { Op::Any });
            }
            Node::Set(s) if !s.strings.is_empty() => {
                // The longest string first.
                let mut l = s.strings.clone();
                l.sort_by_key(|x| std::cmp::Reverse(x.len()));
                let mut alts: Vec<Node> = l.iter().map(|x| Node::Seq(x.iter().map(|&c| Node::Char(c)).collect())).collect();
                let plain = Node::Set(Box::new(Set { strings: Vec::new(), ..(**s).clone() }));
                let at = alts.iter().position(|a| matches!(a, Node::Seq(v) if v.is_empty())).unwrap_or(alts.len());
                alts.insert(at, plain);
                self.node(&Node::Alt(alts))?;
            }
            Node::Set(s) => {
                if self.flags.i {
                    let i = Set::new(folded(s, self.unicode));
                    let i = self.set(i);
                    self.emit(Op::SetI(i));
                } else {
                    let i = self.set((**s).clone());
                    self.emit(Op::Set(i));
                }
            }
            Node::Seq(l) => {
                if self.back {
                    for n in l.iter().rev() {
                        self.node(n)?;
                    }
                } else {
                    for n in l {
                        self.node(n)?;
                    }
                }
            }
            Node::Alt(l) => {
                let mut ends = Vec::new();
                for (i, n) in l.iter().enumerate() {
                    if i + 1 < l.len() {
                        let s = self.emit(Op::Split(0));
                        self.node(n)?;
                        ends.push(self.emit(Op::Jump(0)));
                        self.ops[s] = Op::Split(self.ops.len() as u32);
                    } else {
                        self.node(n)?;
                    }
                }
                for e in ends {
                    self.ops[e] = Op::Jump(self.ops.len() as u32);
                }
            }
            Node::Group(n, i) => {
                let (a, b) = if self.back { (i * 2 + 1, i * 2) } else { (i * 2, i * 2 + 1) };
                self.emit(Op::Save(a));
                self.node(n)?;
                self.emit(Op::Save(b));
            }
            Node::Flags(n, f) => {
                let old = std::mem::replace(&mut self.flags, *f);
                self.node(n)?;
                self.flags = old;
            }
            Node::Repeat(n, lo, hi, greedy, groups) => {
                if *hi == 0 {
                    return Ok(());
                }
                if let Some(s) = self.single(n) {
                    let s = self.set(s);
                    self.emit(Op::Run(s, *lo, *hi, *greedy));
                    return Ok(());
                }
                if (*lo, *hi) == (0, 1) {
                    let s = self.emit(Op::Split(0));
                    if groups.0 < groups.1 {
                        self.emit(Op::Clear(groups.0 + 1, groups.1));
                    }
                    let c = self.counters;
                    self.counters += 2;
                    self.emit(Op::Mark(c + 1));
                    self.node(n)?;
                    // A pass that takes nothing does not count.
                    self.emit(Op::Again(c, u32::MAX, 0, true, 0));
                    let to = self.ops.len() as u32;
                    self.ops[s] = if *greedy { Op::Split(to) } else { Op::SplitLast(to) };
                    return Ok(());
                }
                let c = self.counters;
                self.counters += 2;
                self.emit(Op::Zero(c));
                let j = self.emit(Op::Jump(0));
                let body = self.ops.len() as u32;
                if groups.0 < groups.1 {
                    self.emit(Op::Clear(groups.0 + 1, groups.1));
                }
                self.emit(Op::Mark(c + 1));
                self.node(n)?;
                self.ops[j] = Op::Jump(self.ops.len() as u32);
                self.emit(Op::Again(c, *lo, *hi, *greedy, body));
            }
            Node::Start => {
                self.emit(if self.flags.m { Op::StartLine } else { Op::Start });
            }
            Node::End => {
                self.emit(if self.flags.m { Op::EndLine } else { Op::End });
            }
            Node::Word(yes) => {
                self.emit(if self.flags.i && self.unicode { Op::WordI(*yes) } else { Op::Word(*yes) });
            }
            Node::Look(n, behind, not) => {
                let l = self.emit(Op::Look(*not, 0));
                let old = std::mem::replace(&mut self.back, *behind);
                self.emit(Op::Back2(*behind));
                self.node(n)?;
                self.emit(Op::Match);
                self.back = old;
                self.ops[l] = Op::Look(*not, self.ops.len() as u32);
            }
            Node::Back(i) => {
                self.emit(if self.flags.i { Op::BackI(vec![*i]) } else { Op::Back(vec![*i]) });
            }
            Node::NamedBack(name) => {
                let Some(l) = self.names.iter().find(|n| n.0 == *name).map(|n| n.1.clone()) else { return Err("Invalid named capture referenced".into()) };
                self.emit(if self.flags.i { Op::BackI(l) } else { Op::Back(l) });
            }
        }
        Ok(())
    }
    /// What a match of a node can start with, and whether it can be empty.
    fn first(&self, n: &Node, f: Flags) -> Option<(Vec<(u32, u32)>, bool)> {
        match n {
            Node::Empty => Some((Vec::new(), true)),
            Node::Char(_) | Node::Any | Node::Set(_) => {
                let c = Compiler { ops: Vec::new(), sets: Vec::new(), counters: 0, flags: f, unicode: self.unicode, names: Vec::new(), back: false };
                c.single(n).map(|s| (s.ranges, false))
            }
            Node::Group(n, _) => self.first(n, f),
            Node::Flags(n, f) => self.first(n, *f),
            Node::Repeat(n, lo, _, _, _) => self.first(n, f).map(|(s, e)| (s, e || *lo == 0)),
            Node::Seq(l) => {
                let mut out = Vec::new();
                for n in l {
                    let (s, e) = self.first(n, f)?;
                    out.extend(s);
                    if !e {
                        return Some((out, false));
                    }
                }
                Some((out, true))
            }
            Node::Alt(l) => {
                let (mut out, mut empty) = (Vec::new(), false);
                for n in l {
                    let (s, e) = self.first(n, f)?;
                    out.extend(s);
                    empty |= e;
                }
                Some((out, empty))
            }
            Node::Start | Node::End | Node::Word(_) | Node::Look(..) => Some((Vec::new(), true)),
            Node::Back(_) | Node::NamedBack(_) => None,
        }
    }
}

/// Is the pattern well formed?
pub fn check(pattern: &[u16], flags: &str) -> Result<(), String> {
    read(pattern, flags, true).map(drop)
}
pub fn compile(pattern: &[u16], flags: &str) -> Result<Program, String> {
    read(pattern, flags, false)
}

/// Check a pattern and compile it. `only`: it is just to be checked, for which the other cases of
/// its letters do not matter.
fn read(pattern: &[u16], flags: &str, only: bool) -> Result<Program, String> {
    let mut seen = 0u32;
    for c in flags.chars() {
        let bit = "dgimsuvy".find(c).ok_or("Invalid regular expression flags")?;
        if seen >> bit & 1 == 1 {
            return Err("Invalid regular expression flags".into());
        }
        seen |= 1 << bit;
    }
    let f = |c: char| flags.contains(c);
    if f('u') && f('v') {
        return Err("Invalid regular expression flags".into());
    }
    let unicode = f('u') || f('v');
    let flags = Flags { i: f('i') && !only, m: f('m'), s: f('s') };
    let mut p = Parser { s: pattern, at: 0, unicode, sets: f('v'), flags, groups: 0, names: Vec::new(), has_names: false, path: Vec::new(), alts: 0, total: 0, depth: 0 };
    p.scan();
    let n = p.alternatives()?;
    if p.at < pattern.len() {
        return Err("Unmatched ')'".into());
    }
    let mut names: Vec<(Vec<u16>, Vec<u32>)> = Vec::new();
    for (n, i, _) in p.names {
        match names.iter_mut().find(|x| x.0 == n) {
            Some(x) => x.1.push(i),
            None => names.push((n, vec![i])),
        }
    }
    let mut c = Compiler { ops: Vec::new(), sets: Vec::new(), counters: 0, flags, unicode, names, back: false };
    c.node(&n)?;
    c.emit(Op::Match);
    let first = c.first(&n, flags).filter(|x| !x.1).map(|x| Set::new(x.0));
    let mut must = Vec::new();
    let mut run = Vec::new();
    required(&n, flags, &mut run, &mut must);
    if run.len() > must.len() {
        must = run;
    }
    let lead = first.as_ref().and_then(|f| (f.ranges.len() == 1 && f.ranges[0].0 == f.ranges[0].1 && f.ranges[0].0 < 0xd800).then(|| f.ranges[0].0));
    Ok(Program { ops: c.ops, sets: c.sets, groups: p.groups + 1, counters: c.counters, names: c.names, unicode, first, lead, must, anchored: anchored(&n, flags), spare: Default::default() })
}

const NO: u32 = u32::MAX;

/// Something to come back to.
enum Undo {
    /// Go on there, at that position.
    Try(u32, u32),
    Save(u32, u32),
    Count(u32, u32),
    /// A run of characters that can give some back, or take more: where to go on, the position,
    /// how far it may go, and the set.
    Less(u32, u32, u32),
    More(u32, u32, u32, u32),
    /// The bottom of a look.
    Floor,
}

struct Matcher<'a, U> {
    p: &'a Program,
    s: &'a [U],
    n: usize,
    caps: Vec<u32>,
    counts: Vec<u32>,
    undo: Vec<Undo>,
    steps: u64,
}

fn is_line(c: u32) -> bool {
    matches!(c, 10 | 13 | 0x2028 | 0x2029)
}

impl<U: Copy + Into<u32> + PartialEq> Matcher<'_, U> {
    #[inline(always)]
    fn next(&self, at: &mut usize) -> u32 {
        let c: u32 = self.s[*at].into();
        *at += 1;
        if self.p.unicode && c & 0xfc00 == 0xd800 && *at < self.n {
            let d: u32 = self.s[*at].into();
            if d & 0xfc00 == 0xdc00 {
                *at += 1;
                return 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00);
            }
        }
        c
    }
    #[inline(always)]
    fn prev(&self, at: &mut usize) -> u32 {
        *at -= 1;
        let c: u32 = self.s[*at].into();
        if self.p.unicode && c & 0xfc00 == 0xdc00 && *at > 0 {
            let d: u32 = self.s[*at - 1].into();
            if d & 0xfc00 == 0xd800 {
                *at -= 1;
                return 0x10000 + ((d - 0xd800) << 10) + (c - 0xdc00);
            }
        }
        c
    }
    fn word(&self, i: usize, fold: bool) -> bool {
        let c: u32 = self.s[i].into();
        matches!(c, 48..=57 | 65..=90 | 95 | 97..=122) || (fold && matches!(c, 0x17f | 0x212a))
    }

    fn save(&mut self, i: u32, v: u32) {
        self.undo.push(Undo::Save(i, self.caps[i as usize]));
        self.caps[i as usize] = v;
    }
    fn count(&mut self, i: u32, v: u32) {
        self.undo.push(Undo::Count(i, self.counts[i as usize]));
        self.counts[i as usize] = v;
    }

    /// Match from an instruction on. Gives the end.
    fn run(&mut self, mut pc: usize, mut at: usize, mut back: bool) -> Result<Option<usize>, ()> {
        let floor = self.undo.len();
        self.undo.push(Undo::Floor);
        let p = self.p;
        macro_rules! fail {
            () => {{
                self.steps += 1;
                if self.steps > 400_000_000 {
                    return Err(());
                }
                loop {
                    match self.undo.pop() {
                        Some(Undo::Try(i, a)) => {
                            pc = i as usize;
                            at = a as usize;
                            break;
                        }
                        Some(Undo::Save(i, v)) => self.caps[i as usize] = v,
                        Some(Undo::Count(i, v)) => self.counts[i as usize] = v,
                        Some(Undo::Less(i, a, least)) => {
                            let mut a = a as usize;
                            if back {
                                self.next(&mut a);
                            } else {
                                self.prev(&mut a);
                            }
                            // Further back at once, to where what follows can match.
                            if let (Op::Char(x), false) = (&p.ops[i as usize], back) {
                                while a as u32 != least && (a >= self.n || self.s[a].into() != *x) && !p.unicode {
                                    a -= 1;
                                }
                            }
                            if a as u32 != least {
                                self.undo.push(Undo::Less(i, a as u32, least));
                            }
                            pc = i as usize;
                            at = a;
                            break;
                        }
                        Some(Undo::More(i, a, left, set)) => {
                            let mut a = a as usize;
                            if (if back { a > 0 } else { a < self.n }) {
                                let c = if back { self.prev(&mut a) } else { self.next(&mut a) };
                                if p.sets[set as usize].has(c) {
                                    if left > 1 {
                                        self.undo.push(Undo::More(i, a as u32, left - 1, set));
                                    }
                                    pc = i as usize;
                                    at = a;
                                    break;
                                }
                            }
                        }
                        Some(Undo::Floor) | None => return Ok(None),
                    }
                }
                continue;
            }};
        }
        macro_rules! take {
            (|$c:ident| $ok:expr) => {{
                if if back { at == 0 } else { at >= self.n } {
                    fail!()
                }
                let $c = if back { self.prev(&mut at) } else { self.next(&mut at) };
                if !$ok {
                    fail!()
                }
            }};
        }
        loop {
            let op = &p.ops[pc];
            pc += 1;
            match op {
                Op::Char(x) => take!(|c| c == *x),
                Op::CharI(x) => take!(|c| fold(c, p.unicode) == *x),
                Op::Any => take!(|c| !is_line(c)),
                Op::All => take!(|c| c <= 0x10ffff),
                Op::Set(i) | Op::SetI(i) => take!(|c| p.sets[*i as usize].has(c)),
                Op::Jump(to) => pc = *to as usize,
                Op::Split(to) => self.undo.push(Undo::Try(*to, at as u32)),
                Op::SplitLast(to) => {
                    self.undo.push(Undo::Try(pc as u32, at as u32));
                    pc = *to as usize;
                }
                Op::Save(i) => self.save(*i, at as u32),
                Op::Clear(a, b) => {
                    for i in a * 2..=b * 2 + 1 {
                        if self.caps[i as usize] != NO {
                            self.save(i, NO);
                        }
                    }
                }
                Op::Start => {
                    if at != 0 {
                        fail!()
                    }
                }
                Op::StartLine => {
                    if at != 0 && !is_line(self.s[at - 1].into()) {
                        fail!()
                    }
                }
                Op::End => {
                    if at != self.n {
                        fail!()
                    }
                }
                Op::EndLine => {
                    if at != self.n && !is_line(self.s[at].into()) {
                        fail!()
                    }
                }
                Op::Word(yes) | Op::WordI(yes) => {
                    let f = matches!(op, Op::WordI(_));
                    let a = at > 0 && self.word(at - 1, f);
                    let b = at < self.n && self.word(at, f);
                    if (a != b) != *yes {
                        fail!()
                    }
                }
                Op::Look(not, to) => {
                    let depth = self.undo.len();
                    let caps = if *not { Some(self.caps.clone()) } else { None };
                    let hit = self.run(pc, at, back)?.is_some();
                    if let Some(c) = caps {
                        self.caps = c;
                        self.undo.truncate(depth);
                    } else if hit {
                        // It will not be tried again, but what it caught must be undone with the rest.
                        let tail = self.undo.split_off(depth);
                        self.undo.extend(tail.into_iter().filter(|u| matches!(u, Undo::Save(..) | Undo::Count(..))));
                    }
                    if hit == *not {
                        fail!()
                    }
                    pc = *to as usize;
                }
                Op::Back2(b) => back = *b,
                Op::Back(l) | Op::BackI(l) => {
                    let Some((a, b)) = l.iter().map(|&i| (self.caps[i as usize * 2], self.caps[i as usize * 2 + 1])).find(|c| c.0 != NO && c.1 != NO) else { continue };
                    let len = (b - a) as usize;
                    if if back { at < len } else { at + len > self.n } {
                        fail!()
                    }
                    let from = if back { at - len } else { at };
                    let i = matches!(op, Op::BackI(_));
                    let same = (0..len).all(|k| {
                        let (x, y): (u32, u32) = (self.s[a as usize + k].into(), self.s[from + k].into());
                        x == y || (i && fold(x, p.unicode) == fold(y, p.unicode))
                    });
                    if !same {
                        fail!()
                    }
                    at = if back { from } else { at + len };
                }
                Op::Zero(c) => {
                    self.count(*c, 0);
                    self.count(*c + 1, NO);
                }
                Op::Mark(c) => self.count(*c, at as u32),
                Op::Again(c, NO, ..) => {
                    if self.counts[*c as usize + 1] == at as u32 {
                        fail!()
                    }
                }
                Op::Again(c, lo, hi, greedy, body) => {
                    let n = self.counts[*c as usize];
                    let entry = self.counts[*c as usize + 1];
                    // The jump here from before the loop has not been through the body yet.
                    let n = if entry == NO { n } else { n + 1 };
                    if n > *lo && entry == at as u32 {
                        fail!()
                    }
                    self.count(*c, n);
                    if n < *lo {
                        pc = *body as usize;
                    } else if n < *hi {
                        if *greedy {
                            self.undo.push(Undo::Try(pc as u32, at as u32));
                            pc = *body as usize;
                        } else {
                            self.undo.push(Undo::Try(*body, at as u32));
                        }
                    }
                }
                Op::Run(set, lo, hi, greedy) => {
                    let s = &p.sets[*set as usize];
                    let mut n = 0;
                    let want = if *greedy { *hi } else { *lo };
                    let mut least = at;
                    while n < want && (if back { at > 0 } else { at < self.n }) {
                        let mut a = at;
                        let c = if back { self.prev(&mut a) } else { self.next(&mut a) };
                        if !s.has(c) {
                            break;
                        }
                        at = a;
                        n += 1;
                        if n == *lo {
                            least = at;
                        }
                    }
                    if n < *lo {
                        fail!()
                    }
                    if *greedy {
                        if at != least {
                            self.undo.push(Undo::Less(pc as u32, at as u32, least as u32));
                        }
                    } else if n < *hi {
                        self.undo.push(Undo::More(pc as u32, at as u32, *hi - n, *set));
                    }
                }
                Op::Match => {
                    let _ = floor;
                    return Ok(Some(at));
                }
            }
        }
    }
}

/// Where a unit first stands in text. On x86-64 sixteen bytes are compared at a time.
#[inline]
fn seek<U: Copy + Into<u32> + PartialEq>(s: &[U], c: u32) -> Option<usize> {
    #[allow(unused_mut)]
    let mut i = 0;
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::*;
        let n = s.len();
        // SAFETY: every x86-64 processor has SSE2. `U` is `u8` or `u16`, told apart by size, so
        // the text is `n` units of that many bytes that are all written, and each load reads 16
        // bytes that lie within it: `i + 16 <= n` bytes, or `i + 8 <= n` units of two. The loads
        // ask for no alignment.
        #[allow(unused_unsafe)]
        unsafe {
            if size_of::<U>() == 1 {
                if c > 0xff {
                    return None;
                }
                let p = s.as_ptr() as *const u8;
                let want = _mm_set1_epi8(c as u8 as i8);
                while i + 16 <= n {
                    let m = _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_loadu_si128(p.add(i) as *const __m128i), want));
                    if m != 0 {
                        return Some(i + m.trailing_zeros() as usize);
                    }
                    i += 16;
                }
            } else if size_of::<U>() == 2 {
                if c > 0xffff {
                    return None;
                }
                let p = s.as_ptr() as *const u16;
                let want = _mm_set1_epi16(c as u16 as i16);
                while i + 8 <= n {
                    let m = _mm_movemask_epi8(_mm_cmpeq_epi16(_mm_loadu_si128(p.add(i) as *const __m128i), want));
                    if m != 0 {
                        return Some(i + m.trailing_zeros() as usize / 2);
                    }
                    i += 8;
                }
            }
        }
    }
    s[i..].iter().position(|&x| x.into() == c).map(|k| i + k)
}

impl Program {
    /// Find a match from a position on, or only just there. Gives the starts and ends of the
    /// groups, with the greatest number for those that took no part. An error: it takes too long.
    pub fn exec(&self, s: Chars, from: usize, sticky: bool) -> Result<Option<Vec<u32>>, ()> {
        match s {
            Chars::One(b) => self.find(b, from, sticky),
            Chars::Two(u) => self.find(u, from, sticky),
        }
    }

    fn find<U: Copy + Into<u32> + PartialEq + TryFrom<u32>>(&self, s: &[U], from: usize, sticky: bool) -> Result<Option<Vec<u32>>, ()> {
        let n = s.len();
        let mut at = from;
        if self.anchored && from > 0 {
            return Ok(None);
        }
        if self.must.len() > 1 {
            let c = self.must[0];
            let mut i = from;
            loop {
                match seek(&s[i..], c) {
                    Some(k) if i + k + self.must.len() <= n => i += k,
                    _ => return Ok(None),
                }
                if s[i..i + self.must.len()].iter().zip(&self.must).all(|(&a, &b)| a.into() == b) {
                    break;
                }
                i += 1;
            }
        }
        // One character that every match starts with?
        let lead: Option<u32> = match self.lead {
            Some(c) if !sticky => match U::try_from(c) {
                Ok(_) => Some(c),
                Err(_) => return Ok(None),
            },
            _ => None,
        };
        let mut m: Option<Matcher<U>> = None;
        let r = loop {
            if let Some(c) = lead {
                match seek(&s[at.min(n)..], c) {
                    Some(i) => at += i,
                    None => break Ok(None),
                }
            } else if let (Some(f), false) = (&self.first, sticky) {
                while at < n {
                    let c: u32 = s[at].into();
                    if f.has(c) || (self.unicode && c & 0xfc00 == 0xd800) {
                        break;
                    }
                    at += 1;
                }
                if at >= n {
                    break Ok(None);
                }
            }
            let m = m.get_or_insert_with(|| Matcher { p: self, s, n, caps: vec![NO; self.groups as usize * 2], counts: vec![0; self.counters as usize], undo: self.spare.take(), steps: 0 });
            match m.run(0, at, false) {
                Ok(Some(end)) => {
                    m.caps[0] = at as u32;
                    m.caps[1] = end as u32;
                    break Ok(Some(std::mem::take(&mut m.caps)));
                }
                Ok(None) => {}
                Err(()) => break Err(()),
            }
            if sticky || at >= n || self.anchored {
                break Ok(None);
            }
            m.undo.clear();
            m.next(&mut at);
        };
        if let Some(mut m) = m {
            if m.undo.capacity() < 1 << 16 {
                m.undo.clear();
                self.spare.set(m.undo);
            }
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeking() {
        for n in 0..70usize {
            let plain = vec![b'a'; n];
            let wide: Vec<u16> = vec![0x161; n];
            assert_eq!(seek(&plain, 'x' as u32), None);
            assert_eq!(seek(&plain, 0x161), None);
            assert_eq!(seek(&wide, 'x' as u32), None);
            assert_eq!(seek(&wide, 0x10161), None);
            for at in 0..n {
                let mut a = plain.clone();
                a[at] = 0xe9;
                let mut w = wide.clone();
                w[at] = 0xe9;
                assert_eq!(seek(&a, 0xe9), Some(at));
                assert_eq!(seek(&w, 0xe9), Some(at));
                assert_eq!(seek(&a[at..], 0xe9), Some(0));
                assert_eq!(seek(&w, 0x161), if at == 0 { (n > 1).then_some(1) } else { Some(0) });
                if at + 3 < n {
                    a[at + 3] = 0xe9;
                    w[at + 3] = 0xe9;
                    assert_eq!(seek(&a, 0xe9), Some(at));
                    assert_eq!(seek(&w, 0xe9), Some(at));
                }
            }
        }
    }

    fn find(p: &str, f: &str, s: &str) -> Option<Vec<Option<String>>> {
        let u: Vec<u16> = s.encode_utf16().collect();
        let p: Vec<u16> = p.encode_utf16().collect();
        let r = compile(&p, f).unwrap().exec(Chars::Two(&u), 0, false).unwrap()?;
        Some(r.chunks(2).map(|c| (c[1] != NO && c[0] != NO).then(|| String::from_utf16_lossy(&u[c[0] as usize..c[1] as usize]))).collect())
    }
    fn all(p: &str, f: &str, s: &str) -> String {
        find(p, f, s).map_or("-".into(), |v| v.iter().map(|x| x.clone().unwrap_or("?".into())).collect::<Vec<_>>().join("|"))
    }

    #[test]
    fn matching() {
        for (p, f, s, want) in [
            ("a+b", "", "xaaab", "aaab"), ("(a|ab)(c|bcd)(d*)", "", "abcd", "abcd|a|bcd|"), ("(z)((a+)?(b+)?(c))*", "", "zaacbbbcac", "zaacbbbcac|z|ac|a|?|c"),
            ("^b", "m", "a\nb", "b"), ("(?<=\\$)\\d+", "", "a $42", "42"), ("(?<!\\$)\\b\\d+", "", "$42 17", "17"), ("(?=(a+))a*b\\1", "", "baaabac", "aba|a"),
            ("(a*)*", "", "b", "|?"), ("(?:a*?)*b", "", "aab", "aab"), ("a{2,3}", "", "aaaa", "aaa"), ("a{2,3}?", "", "aaaa", "aa"), ("[^]", "", "\n", "\n"),
            ("(?<y>\\d{4})-\\k<y>", "", "2020-2020", "2020-2020|2020"), ("\\u{1f600}", "u", "x\u{1f600}", "\u{1f600}"), (".", "su", "\u{1f600}", "\u{1f600}"),
            ("[a-z]+", "i", "123ABC", "ABC"), ("\\bfoo\\b", "", "a foo b", "foo"), ("(?!foo)...", "", "foobar", "oob"), ("[\\p{Lu}--[A-C]]+", "v", "ABCDE", "DE"),
            ("(?i:a)b", "", "Ab", "Ab"), ("(?<=(\\d+)(\\d+))$", "", "1053", "|1|053"), ("(?<=\\1(.))x", "", "aax", "x|a"), ("x*", "", "aaa", ""), ("(^|[^\\\\])\"b(-?\\d+)c", "", "\"b\"b12c", "b\"b12c|b|12"), ("(?:ab){2,}c", "", "ababc", "ababc"), (".*b", "", "abbc", "abb"), ("^a|^b", "", "ba", "b"), ("\\W", "iu", "s\u{17f}!", "!"),
        ] {
            assert_eq!(all(p, f, s), want, "/{p}/{f} on {s}");
        }
        assert!(find("a{2}", "", "a").is_none());
        assert!(find("^a", "", "ba").is_none());
    }

    #[test]
    fn errors() {
        for (p, f) in [("(", ""), ("a**", ""), ("[b-a]", ""), ("\\", ""), ("(?<a>x)(?<a>y)", ""), ("a{2,1}", ""), ("\\u{110000}", "u"), ("{", "u"), ("\\-", "u"), ("a", "gg"), ("a", "uv"), ("\\k<a>(?<b>x)", ""), ("+", "")] {
            assert!(compile(&p.encode_utf16().collect::<Vec<_>>(), f).is_err(), "/{p}/{f}");
        }
        for (p, f) in [("{", ""), ("a{", ""), ("a{1", ""), ("]", ""), ("\\-", ""), ("\\k", ""), ("(?<a>x)|(?<a>y)", ""), ("\\c", ""), ("(?=a)*", "")] {
            assert!(compile(&p.encode_utf16().collect::<Vec<_>>(), f).is_ok(), "/{p}/{f}");
        }
    }
}
