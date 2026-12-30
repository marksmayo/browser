//! Source text to tokens, one at a time: what a slash means depends on what the parser expects.

use crate::ast::Pos;
use crate::atoms::*;
use crate::value::Key;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[rustfmt::skip]
pub enum T {
    End, Name, Private, Num, Big, Str, Template,
    LBrace, RBrace, LParen, RParen, LBrack, RBrack, Dot, Dots, Semi, Comma, Quest, QuestDot, Colon, Arrow, Tilde, Not,
    Lt, Gt, Le, Ge, EqEq, NotEq, EqEqEq, NotEqEq, Plus, Minus, Star, Slash, Percent, StarStar, PlusPlus, MinusMinus,
    Shl, Shr, UShr, And, Or, Xor, AndAnd, OrOr, QuestQuest,
    // Assignments, in the order of the operators.
    Assign, PlusEq, MinusEq, StarEq, SlashEq, PercentEq, StarStarEq, ShlEq, ShrEq, UShrEq, AndEq, OrEq, XorEq,
    AndAndEq, OrOrEq, QuestQuestEq,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub t: T,
    pub start: Pos,
    pub end: Pos,
    /// A line ended before it.
    pub nl: bool,
    /// Written with a backslash: a keyword that is none.
    pub escaped: bool,
    pub name: Key,
    pub num: f64,
}

pub type LexRes<X> = Result<X, (String, Pos)>;

pub struct Lexer {
    pub src: Rc<crate::ast::Source>,
    pub at: usize,
    /// HTML-like comments are allowed, as they are in scripts but not in modules.
    pub html: bool,
    pub strict: bool,
    /// The last string or number used an octal form that strict code must not.
    pub octal: Option<Pos>,
}

pub fn is_space(c: u16) -> bool {
    matches!(c, 9 | 11 | 12 | 32 | 0xa0 | 0xfeff | 0x1680 | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000)
}
pub fn is_line(c: u16) -> bool {
    matches!(c, 10 | 13 | 0x2028 | 0x2029)
}
fn id_start(c: u32) -> bool {
    match c {
        36 | 95 | 65..=90 | 97..=122 => true,
        0..=127 => false,
        0x2118 | 0x212e | 0x309b | 0x309c | 0x1885 | 0x1886 => true,
        0x2e2f => false,
        _ => char::from_u32(c).is_some_and(|c| c.is_alphabetic() && !is_mark(c as u32) || c.is_numeric() && matches!(c as u32, 0x16ee..=0x16f0 | 0x2160..=0x2188 | 0x3007 | 0x3021..=0x3029 | 0x3038..=0x303a | 0xa6e6..=0xa6ef | 0x10140..=0x10174 | 0x10341 | 0x1034a | 0x103d1..=0x103d5 | 0x12400..=0x1246e)),
    }
}
/// Vowel signs and the like, which count as alphabetic but start no name.
fn is_mark(c: u32) -> bool {
    matches!(c, 0x300..=0x36f | 0x483..=0x487 | 0x5b0..=0x5c7 | 0x610..=0x61a | 0x64b..=0x65f | 0x670 | 0x6d6..=0x6dc | 0x900..=0x903 | 0x93a..=0x93c | 0x93e..=0x94f | 0x203f | 0x20d0..=0x20f0 | 0xfe00..=0xfe0f | 0xfe20..=0xfe2f)
}
fn id_part(c: u32) -> bool {
    match c {
        48..=57 => true,
        0..=127 => id_start(c),
        0x200c | 0x200d | 0xb7 | 0x387 | 0x203f | 0x2040 | 0x2054 | 0xe0100..=0xe01ef => true,
        _ => id_start(c) || is_mark(c) || char::from_u32(c).is_some_and(|c| c.is_alphabetic() || (c.is_numeric() && c.to_digit(36).is_none() && is_digit_letter(c as u32))),
    }
}
/// Decimal digits of other scripts.
fn is_digit_letter(c: u32) -> bool {
    matches!(c, 0x660..=0x669 | 0x6f0..=0x6f9 | 0x7c0..=0x7c9 | 0x966..=0x96f | 0x9e6..=0x9ef | 0xa66..=0xa6f | 0xe50..=0xe59 | 0xff10..=0xff19 | 0x1d7ce..=0x1d7ff)
}

fn hex(c: u16) -> Option<u32> {
    char::from_u32(c as u32).and_then(|c| c.to_digit(16))
}

impl Lexer {
    pub fn new(src: Rc<crate::ast::Source>) -> Lexer {
        Lexer { src, at: 0, html: true, strict: false, octal: None }
    }
    #[inline(always)]
    fn peek(&self, n: usize) -> u16 {
        self.src.text.get(self.at + n).copied().unwrap_or(0)
    }
    fn err<X>(&self, m: &str) -> LexRes<X> {
        Err((m.to_string(), self.at as Pos))
    }
    /// The character here, which may take two units.
    fn code_point(&self) -> (u32, usize) {
        let c = self.peek(0) as u32;
        let d = self.peek(1) as u32;
        if (0xd800..0xdc00).contains(&c) && (0xdc00..0xe000).contains(&d) { (0x10000 + ((c - 0xd800) << 10) + d - 0xdc00, 2) } else { (c, 1) }
    }

    /// Skip space and comments; whether a line ended in them.
    fn skip(&mut self, mut nl: bool) -> LexRes<bool> {
        loop {
            let c = self.peek(0);
            if c == 32 || c == 9 {
                self.at += 1;
            } else if is_line(c) {
                nl = true;
                self.at += 1;
            } else if c == b'/' as u16 && self.peek(1) == b'/' as u16 {
                self.line_comment();
            } else if c == b'/' as u16 && self.peek(1) == b'*' as u16 {
                self.at += 2;
                loop {
                    if self.at >= self.src.text.len() {
                        return self.err("Unterminated comment");
                    }
                    let c = self.peek(0);
                    if c == b'*' as u16 && self.peek(1) == b'/' as u16 {
                        self.at += 2;
                        break;
                    }
                    nl |= is_line(c);
                    self.at += 1;
                }
            } else if self.html && c == b'<' as u16 && self.peek(1) == b'!' as u16 && self.peek(2) == b'-' as u16 && self.peek(3) == b'-' as u16 {
                self.line_comment();
            } else if self.html && (nl || self.at == 0) && c == b'-' as u16 && self.peek(1) == b'-' as u16 && self.peek(2) == b'>' as u16 {
                self.line_comment();
            } else if c == b'#' as u16 && self.at == 0 && self.peek(1) == b'!' as u16 {
                self.line_comment();
            } else if c > 13 && c < 128 || !is_space(c) {
                return Ok(nl);
            } else {
                self.at += 1;
            }
        }
    }
    fn line_comment(&mut self) {
        while self.at < self.src.text.len() && !is_line(self.peek(0)) {
            self.at += 1;
        }
    }

    pub fn next(&mut self, core: &mut Core) -> LexRes<Token> {
        let at_start = self.at == 0;
        let nl = self.skip(at_start)?;
        let start = self.at as Pos;
        let mut tok = Token { t: T::End, start, end: start, nl, escaped: false, name: Key::NONE, num: 0.0 };
        if self.at >= self.src.text.len() {
            return Ok(tok);
        }
        let c = self.peek(0);
        if c < 128 && (c as u8).is_ascii_digit() || (c == b'.' as u16 && (48..58).contains(&self.peek(1))) {
            self.number(&mut tok, core)?;
        } else if c == b'"' as u16 || c == b'\'' as u16 {
            self.string(&mut tok, core)?;
        } else if c == b'`' as u16 {
            self.at += 1;
            tok.t = T::Template;
        } else if c == b'#' as u16 {
            self.at += 1;
            if !(id_start(self.code_point().0) || self.peek(0) == b'\\' as u16) {
                return self.err("Invalid or unexpected token");
            }
            let mut name = vec![b'#' as u16];
            self.name(&mut name)?;
            tok.t = T::Private;
            tok.name = core.atom(&name);
        } else if c == b'\\' as u16 || id_start(self.code_point().0) {
            tok.t = T::Name;
            // Mostly there is no escape in it, and it can be taken as it stands.
            let mut i = self.at;
            let text = &self.src.text;
            while i < text.len() && text[i] < 128 && id_part(text[i] as u32) {
                i += 1;
            }
            if i < text.len() && (text[i] == b'\\' as u16 || text[i] >= 128) {
                let mut name = Vec::new();
                tok.escaped = self.name(&mut name)?;
                tok.name = core.atom(&name);
            } else {
                let src = self.src.clone();
                tok.name = core.atom(&src.text[self.at..i]);
                self.at = i;
            }
        } else {
            tok.t = self.punct()?;
        }
        tok.end = self.at as Pos;
        Ok(tok)
    }

    /// Read a name; whether it had an escape in it.
    fn name(&mut self, out: &mut Vec<u16>) -> LexRes<bool> {
        let mut escaped = false;
        let first = out.len();
        loop {
            let (mut c, n) = self.code_point();
            if c == b'\\' as u32 {
                if self.peek(1) != b'u' as u16 {
                    return self.err("Invalid Unicode escape sequence");
                }
                self.at += 2;
                c = match self.unicode_escape() {
                    Some(c) => c,
                    None => return self.err("Invalid Unicode escape sequence"),
                };
                escaped = true;
                if !(if out.len() == first { id_start(c) } else { id_part(c) }) {
                    return self.err("Invalid Unicode escape sequence");
                }
            } else if self.at < self.src.text.len() && (if out.len() == first { id_start(c) } else { id_part(c) }) {
                self.at += n;
            } else {
                return Ok(escaped);
            }
            push_cp(out, c);
        }
    }

    /// After `\u`.
    fn unicode_escape(&mut self) -> Option<u32> {
        let mut v = 0;
        if self.peek(0) == b'{' as u16 {
            self.at += 1;
            let from = self.at;
            while let Some(d) = hex(self.peek(0)) {
                v = v * 16 + d;
                self.at += 1;
                if v > 0x10ffff {
                    return None;
                }
            }
            if self.peek(0) != b'}' as u16 || self.at == from {
                return None;
            }
            self.at += 1;
        } else {
            for _ in 0..4 {
                v = v * 16 + hex(self.peek(0))?;
                self.at += 1;
            }
        }
        Some(v)
    }

    fn digits(&mut self, radix: u32, out: &mut String) -> LexRes<()> {
        let mut last = b'_';
        loop {
            let c = self.peek(0);
            if c == b'_' as u16 {
                if last == b'_' {
                    return self.err("Numeric separators are not allowed here");
                }
                last = b'_';
            } else if c < 128 && (c as u8 as char).is_digit(radix) {
                out.push(c as u8 as char);
                last = c as u8;
            } else {
                break;
            }
            self.at += 1;
        }
        if last == b'_' && !out.is_empty() && self.at > 0 && self.src.text[self.at - 1] == b'_' as u16 {
            return self.err("Numeric separators are not allowed at the end of numeric literals");
        }
        Ok(())
    }

    fn number(&mut self, tok: &mut Token, core: &mut Core) -> LexRes<()> {
        tok.t = T::Num;
        let mut s = String::new();
        let radix = match (self.peek(0) as u8, self.peek(1) as u8 | 32) {
            (b'0', b'x') => 16,
            (b'0', b'o') => 8,
            (b'0', b'b') => 2,
            _ => 10,
        };
        let mut big = true;
        if radix != 10 {
            self.at += 2;
            self.digits(radix, &mut s)?;
            if s.is_empty() {
                return self.err("Invalid or unexpected token");
            }
            tok.num = crate::number::parse_radix(&s, radix);
        } else if self.peek(0) == 48 && (48..58).contains(&self.peek(1)) {
            // 017 is octal, 018 and 019 are not.
            self.octal = Some(self.at as Pos);
            if self.strict {
                return self.err("Octal literals are not allowed in strict mode.");
            }
            big = false;
            while (48..58).contains(&self.peek(0)) {
                s.push(self.peek(0) as u8 as char);
                self.at += 1;
            }
            if s.bytes().all(|b| b < b'8') {
                tok.num = crate::number::parse_radix(&s, 8);
            } else {
                if self.peek(0) == b'.' as u16 {
                    s.push('.');
                    self.at += 1;
                    let mut f = String::new();
                    self.digits(10, &mut f)?;
                    s += &f;
                }
                tok.num = s.parse().unwrap_or(f64::NAN);
            }
        } else {
            if self.peek(0) != b'.' as u16 {
                self.digits(10, &mut s)?;
            }
            if self.peek(0) == b'.' as u16 {
                big = false;
                self.at += 1;
                let mut f = String::new();
                if self.peek(0) == b'_' as u16 {
                    return self.err("Numeric separators are not allowed here");
                }
                self.digits(10, &mut f)?;
                s.push('.');
                s += &f;
            }
            if self.peek(0) | 32 == b'e' as u16 {
                big = false;
                let neg = self.peek(1);
                let signed = neg == b'-' as u16 || neg == b'+' as u16;
                self.at += 1 + signed as usize;
                let mut e = String::new();
                self.digits(10, &mut e)?;
                if e.is_empty() {
                    return self.err("Invalid or unexpected token");
                }
                s.push('e');
                if neg == b'-' as u16 {
                    s.push('-');
                }
                s += &e;
            }
            tok.num = s.parse().unwrap_or(0.0);
        }
        if big && self.peek(0) == b'n' as u16 {
            self.at += 1;
            tok.t = T::Big;
            let text = match radix {
                16 => format!("0x{s}"),
                8 => format!("0o{s}"),
                2 => format!("0b{s}"),
                _ => s,
            };
            let u: Vec<u16> = text.encode_utf16().collect();
            tok.name = core.atom(&u);
        }
        if self.at < self.src.text.len() && (id_start(self.code_point().0) || (48..58).contains(&self.peek(0)) || self.peek(0) == b'\\' as u16) {
            return self.err("Invalid or unexpected token");
        }
        Ok(())
    }

    /// Read an escape after its backslash. None: it is not valid.
    fn escape(&mut self, out: &mut Vec<u16>, template: bool) -> Option<()> {
        let c = self.peek(0);
        self.at += 1;
        match c {
            0x6e => out.push(10),
            0x74 => out.push(9),
            0x72 => out.push(13),
            0x62 => out.push(8),
            0x66 => out.push(12),
            0x76 => out.push(11),
            13 => {
                if self.peek(0) == 10 {
                    self.at += 1;
                }
            }
            10 | 0x2028 | 0x2029 => {}
            0x78 => {
                let v = hex(self.peek(0))? * 16 + hex(self.peek(1))?;
                self.at += 2;
                out.push(v as u16);
            }
            0x75 => {
                let v = self.unicode_escape()?;
                push_cp(out, v);
            }
            48..=57 => {
                let next_digit = (48..58).contains(&self.peek(0));
                if c == 48 && !next_digit {
                    out.push(0);
                } else if template {
                    return None;
                } else {
                    self.octal = Some(self.at as Pos - 1);
                    if self.strict {
                        return None;
                    }
                    if c >= 56 {
                        out.push(c);
                    } else {
                        let mut v = c - 48;
                        for _ in 0..if c < 52 { 2 } else { 1 } {
                            if (48..56).contains(&self.peek(0)) {
                                v = v * 8 + self.peek(0) - 48;
                                self.at += 1;
                            }
                        }
                        out.push(v);
                    }
                }
            }
            _ => out.push(c),
        }
        Some(())
    }

    fn string(&mut self, tok: &mut Token, core: &mut Core) -> LexRes<()> {
        tok.t = T::Str;
        let q = self.peek(0);
        self.at += 1;
        let from = self.at;
        let mut out: Option<Vec<u16>> = None;
        loop {
            if self.at >= self.src.text.len() {
                return self.err("Invalid or unexpected token");
            }
            let c = self.peek(0);
            if c == q {
                break;
            }
            if c == 10 || c == 13 {
                return self.err("Invalid or unexpected token");
            }
            if c == b'\\' as u16 {
                tok.escaped = true;
                let mut v = out.take().unwrap_or_else(|| self.src.text[from..self.at].to_vec());
                self.at += 1;
                if self.escape(&mut v, false).is_none() {
                    return self.err("Invalid escape sequence");
                }
                out = Some(v);
                continue;
            }
            if let Some(o) = &mut out {
                o.push(c);
            }
            self.at += 1;
        }
        let src = self.src.clone();
        tok.name = core.atom(out.as_deref().unwrap_or(&src.text[from..self.at]));
        self.at += 1;
        Ok(())
    }

    /// Read a piece of a template, from after the ` or } to after the next ${ or `. Gives the
    /// piece and whether it was the last.
    pub fn template(&mut self, core: &mut Core) -> LexRes<(crate::ast::Quasi, bool)> {
        let (mut cooked, mut raw) = (Some(Vec::new()), Vec::new());
        loop {
            if self.at >= self.src.text.len() {
                return self.err("Unterminated template literal");
            }
            let c = self.peek(0);
            let last = c == b'`' as u16;
            if last || (c == b'$' as u16 && self.peek(1) == b'{' as u16) {
                self.at += 2 - last as usize;
                let cooked = cooked.map(|c| core.atom(&c));
                return Ok((crate::ast::Quasi { cooked, raw: core.atom(&raw) }, last));
            }
            if c == b'\\' as u16 {
                let from = self.at;
                self.at += 1;
                let ok = match &mut cooked {
                    Some(v) => self.escape(v, true).is_some(),
                    None => self.escape(&mut Vec::new(), true).is_some(),
                };
                if !ok {
                    cooked = None;
                    self.at = from + 2;
                }
                let mut i = from;
                while i < self.at {
                    let c = self.src.text[i];
                    if c == 13 {
                        raw.push(10);
                        if i + 1 < self.at && self.src.text[i + 1] == 10 {
                            i += 1;
                        }
                    } else {
                        raw.push(c);
                    }
                    i += 1;
                }
                continue;
            }
            self.at += 1;
            let c = if c == 13 {
                if self.peek(0) == 10 {
                    self.at += 1;
                }
                10
            } else {
                c
            };
            raw.push(c);
            if let Some(v) = &mut cooked {
                v.push(c);
            }
        }
    }

    /// Read a regular expression from its slash. Gives the pattern and the flags.
    pub fn regex(&mut self, start: Pos, core: &mut Core) -> LexRes<(Key, Key)> {
        self.at = start as usize + 1;
        let from = self.at;
        let mut class = false;
        loop {
            if self.at >= self.src.text.len() || is_line(self.peek(0)) {
                return self.err("Invalid regular expression: missing /");
            }
            match self.peek(0) as u32 {
                0x5c => self.at += 1,
                0x5b => class = true,
                0x5d => class = false,
                0x2f if !class => break,
                _ => {}
            }
            if is_line(self.peek(0)) {
                return self.err("Invalid regular expression: missing /");
            }
            self.at += 1;
        }
        let src = self.src.clone();
        let pattern = core.atom(&src.text[from..self.at]);
        self.at += 1;
        let from = self.at;
        while self.at < src.text.len() && id_part(self.code_point().0) {
            self.at += 1;
        }
        Ok((pattern, core.atom(&src.text[from..self.at])))
    }

    fn punct(&mut self) -> LexRes<T> {
        let c = self.peek(0);
        let (d, e, f) = (self.peek(1) as u8, self.peek(2) as u8, self.peek(3) as u8);
        if c > 127 {
            return self.err("Invalid or unexpected token");
        }
        let (t, n) = match (c as u8, d, e, f) {
            (b'{', ..) => (T::LBrace, 1),
            (b'}', ..) => (T::RBrace, 1),
            (b'(', ..) => (T::LParen, 1),
            (b')', ..) => (T::RParen, 1),
            (b'[', ..) => (T::LBrack, 1),
            (b']', ..) => (T::RBrack, 1),
            (b'.', b'.', b'.', _) => (T::Dots, 3),
            (b'.', ..) => (T::Dot, 1),
            (b';', ..) => (T::Semi, 1),
            (b',', ..) => (T::Comma, 1),
            (b':', ..) => (T::Colon, 1),
            (b'~', ..) => (T::Tilde, 1),
            (b'?', b'?', b'=', _) => (T::QuestQuestEq, 3),
            (b'?', b'?', ..) => (T::QuestQuest, 2),
            (b'?', b'.', x, _) if !x.is_ascii_digit() => (T::QuestDot, 2),
            (b'?', ..) => (T::Quest, 1),
            (b'=', b'=', b'=', _) => (T::EqEqEq, 3),
            (b'=', b'=', ..) => (T::EqEq, 2),
            (b'=', b'>', ..) => (T::Arrow, 2),
            (b'=', ..) => (T::Assign, 1),
            (b'!', b'=', b'=', _) => (T::NotEqEq, 3),
            (b'!', b'=', ..) => (T::NotEq, 2),
            (b'!', ..) => (T::Not, 1),
            (b'+', b'+', ..) => (T::PlusPlus, 2),
            (b'+', b'=', ..) => (T::PlusEq, 2),
            (b'+', ..) => (T::Plus, 1),
            (b'-', b'-', ..) => (T::MinusMinus, 2),
            (b'-', b'=', ..) => (T::MinusEq, 2),
            (b'-', ..) => (T::Minus, 1),
            (b'*', b'*', b'=', _) => (T::StarStarEq, 3),
            (b'*', b'*', ..) => (T::StarStar, 2),
            (b'*', b'=', ..) => (T::StarEq, 2),
            (b'*', ..) => (T::Star, 1),
            (b'/', b'=', ..) => (T::SlashEq, 2),
            (b'/', ..) => (T::Slash, 1),
            (b'%', b'=', ..) => (T::PercentEq, 2),
            (b'%', ..) => (T::Percent, 1),
            (b'<', b'<', b'=', _) => (T::ShlEq, 3),
            (b'<', b'<', ..) => (T::Shl, 2),
            (b'<', b'=', ..) => (T::Le, 2),
            (b'<', ..) => (T::Lt, 1),
            (b'>', b'>', b'>', b'=') => (T::UShrEq, 4),
            (b'>', b'>', b'>', _) => (T::UShr, 3),
            (b'>', b'>', b'=', _) => (T::ShrEq, 3),
            (b'>', b'>', ..) => (T::Shr, 2),
            (b'>', b'=', ..) => (T::Ge, 2),
            (b'>', ..) => (T::Gt, 1),
            (b'&', b'&', b'=', _) => (T::AndAndEq, 3),
            (b'&', b'&', ..) => (T::AndAnd, 2),
            (b'&', b'=', ..) => (T::AndEq, 2),
            (b'&', ..) => (T::And, 1),
            (b'|', b'|', b'=', _) => (T::OrOrEq, 3),
            (b'|', b'|', ..) => (T::OrOr, 2),
            (b'|', b'=', ..) => (T::OrEq, 2),
            (b'|', ..) => (T::Or, 1),
            (b'^', b'=', ..) => (T::XorEq, 2),
            (b'^', ..) => (T::Xor, 1),
            _ => return self.err("Invalid or unexpected token"),
        };
        self.at += n;
        Ok(t)
    }
}

pub fn push_cp(out: &mut Vec<u16>, c: u32) {
    if c > 0xffff {
        out.push((0xd800 + ((c - 0x10000) >> 10)) as u16);
        out.push((0xdc00 + ((c - 0x10000) & 0x3ff)) as u16);
    } else {
        out.push(c as u16);
    }
}
