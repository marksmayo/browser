//! The objects a PDF file is made of, and reading them out of bytes (PDF 32000-1, 7.2 and 7.3).
//! Content streams are made of the same things, with operators between them.

use std::rc::Rc;

/// How deep arrays and dictionaries may hold one another.
const DEEPEST: usize = 64;
/// The most things one array or dictionary is read to hold.
const MOST: usize = 4 << 20;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Obj {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Str(Rc<Vec<u8>>),
    Name(Rc<str>),
    Array(Rc<Vec<Obj>>),
    Dict(Rc<Dict>),
    Stream(Rc<Stream>),
    Ref(u32, u16),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dict(pub Vec<(Rc<str>, Obj)>);

#[derive(Debug, PartialEq)]
pub struct Stream {
    pub dict: Dict,
    /// Where its bytes lie in the file, and how many they are.
    pub at: usize,
    pub len: usize,
    /// The object it is: part of the key that deciphers it.
    pub id: (u32, u16),
    /// The bytes themselves, where the stream was made here and is not in the file.
    pub own: Option<Rc<Vec<u8>>>,
}

impl Stream {
    /// A stream made here.
    pub fn made(dict: Dict, data: Vec<u8>) -> Obj {
        Obj::Stream(Rc::new(Stream { dict, at: 0, len: data.len(), id: (0, 0), own: Some(Rc::new(data)) }))
    }
}

impl Dict {
    /// What a key has, as the file wrote it (it may be a reference).
    pub fn get(&self, key: &str) -> Option<&Obj> {
        self.0.iter().find(|e| &*e.0 == key).map(|e| &e.1)
    }
    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
    pub fn set(&mut self, key: &str, v: Obj) {
        match self.0.iter_mut().find(|e| &*e.0 == key) {
            Some(e) => e.1 = v,
            None => self.0.push((key.into(), v)),
        }
    }
    pub fn remove(&mut self, key: &str) {
        self.0.retain(|e| &*e.0 != key);
    }
    /// The dictionary with a key set, for writing one out.
    pub fn with(mut self, key: &str, v: Obj) -> Dict {
        self.set(key, v);
        self
    }
    pub fn name(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|o| o.name())
    }
    /// A name written out, never a reference: `/Type` and its like.
    pub fn is(&self, key: &str, name: &str) -> bool {
        self.name(key) == Some(name)
    }
}

impl From<Dict> for Obj {
    fn from(d: Dict) -> Obj {
        Obj::Dict(Rc::new(d))
    }
}

impl Obj {
    pub fn of(name: &str) -> Obj {
        Obj::Name(name.into())
    }
    pub fn list(items: Vec<Obj>) -> Obj {
        Obj::Array(Rc::new(items))
    }
    pub fn numbers(n: &[f32]) -> Obj {
        Obj::list(n.iter().map(|v| Obj::Real(*v as f64)).collect())
    }
    pub fn name(&self) -> Option<&str> {
        match self {
            Obj::Name(n) => Some(n),
            _ => None,
        }
    }
    pub fn int(&self) -> Option<i64> {
        match self {
            Obj::Int(i) => Some(*i),
            Obj::Real(r) if r.is_finite() => Some(*r as i64),
            _ => None,
        }
    }
    pub fn num(&self) -> Option<f32> {
        match self {
            Obj::Int(i) => Some(*i as f32),
            Obj::Real(r) => Some(*r as f32),
            _ => None,
        }
    }
    pub fn bool(&self) -> Option<bool> {
        match self {
            Obj::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn array(&self) -> Option<&[Obj]> {
        match self {
            Obj::Array(a) => Some(a),
            _ => None,
        }
    }
    /// The dictionary of a dictionary or of a stream.
    pub fn dict(&self) -> Option<&Dict> {
        match self {
            Obj::Dict(d) => Some(d),
            Obj::Stream(s) => Some(&s.dict),
            _ => None,
        }
    }
    pub fn stream(&self) -> Option<&Rc<Stream>> {
        match self {
            Obj::Stream(s) => Some(s),
            _ => None,
        }
    }
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Obj::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Obj::Null)
    }
    /// The numbers of an array of numbers, as many as there are at its start.
    pub fn nums(&self) -> Vec<f32> {
        self.array().map(|a| a.iter().map_while(|o| o.num()).collect()).unwrap_or_default()
    }
}

/// A text string as a PDF writes it: UTF-16 with a byte order mark, UTF-8 with one, or
/// PDFDocEncoding (7.9.2.2), which is Latin-1 but for a few rows.
pub fn text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) || bytes.starts_with(&[0xFF, 0xFE]) {
        let big = bytes[0] == 0xFE;
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|p| if big { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) }).collect();
        // Language tags (an escape, a code, an escape) are no part of the text.
        let mut out = String::new();
        let mut skip = false;
        for c in char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')) {
            if c == '\u{1B}' {
                skip = !skip;
            } else if !skip {
                out.push(c);
            }
        }
        return out;
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    bytes.iter().map(|&b| pdf_doc(b)).collect()
}

fn pdf_doc(b: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{192}', '\u{2044}', '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}', '\u{201D}', '\u{2018}',
        '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}', '\u{141}', '\u{152}', '\u{160}', '\u{178}', '\u{17D}', '\u{131}', '\u{142}', '\u{153}', '\u{161}', '\u{17E}', '\u{FFFD}',
    ];
    match b {
        0x18..=0x1F => ['\u{2D8}', '\u{2C7}', '\u{2C6}', '\u{2D9}', '\u{2DD}', '\u{2DB}', '\u{2DA}', '\u{2DC}'][(b - 0x18) as usize],
        0x80..=0x9F => HIGH[(b - 0x80) as usize],
        0xA0 => '\u{20AC}',
        _ => b as char,
    }
}

/// Text as a PDF writes it: a byte to a character where PDFDocEncoding has them all, else UTF-16.
pub fn untext(s: &str) -> Vec<u8> {
    let plain: Option<Vec<u8>> = s.chars().map(|c| if matches!(c, '\t' | '\n' | '\r' | ' '..='~') { Some(c as u8) } else { (0x18..=0xFFu8).filter(|b| !(0x20..0x80).contains(b)).find(|&b| pdf_doc(b) == c && c != '\u{FFFD}') }).collect();
    // What would be taken for the mark of another encoding is written in the one that has a mark of its own.
    plain.filter(|p| !p.starts_with(&[0xFE, 0xFF]) && !p.starts_with(&[0xFF, 0xFE]) && !p.starts_with(&[0xEF, 0xBB, 0xBF])).unwrap_or_else(|| [0xFE, 0xFF].into_iter().chain(s.encode_utf16().flat_map(u16::to_be_bytes)).collect())
}

pub fn is_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

pub fn is_delim(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

fn is_regular(b: u8) -> bool {
    !is_space(b) && !is_delim(b)
}

fn hex(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

/// One thing read: an object, or a word that is none (an operator, or `obj`, `stream`, `R`).
#[derive(Debug, PartialEq)]
pub enum Tok<'a> {
    Obj(Obj),
    Op(&'a [u8]),
    End,
}

pub struct Lexer<'a> {
    pub data: &'a [u8],
    pub pos: usize,
    /// Read `12 0 R` as a reference: so in files, not in content streams.
    pub refs: bool,
}

impl<'a> Lexer<'a> {
    pub fn new(data: &'a [u8], pos: usize, refs: bool) -> Lexer<'a> {
        Lexer { data, pos: pos.min(data.len()), refs }
    }

    pub fn skip_space(&mut self) {
        while let Some(&b) = self.data.get(self.pos) {
            if is_space(b) {
                self.pos += 1;
            } else if b == b'%' {
                while self.data.get(self.pos).is_some_and(|&b| b != b'\n' && b != b'\r') {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    /// The word of regular characters here, without taking it.
    pub fn peek_word(&mut self) -> &'a [u8] {
        self.skip_space();
        let end = self.data[self.pos..].iter().position(|&b| !is_regular(b)).map_or(self.data.len(), |n| self.pos + n);
        &self.data[self.pos..end]
    }

    /// Take a word if it is the next thing.
    pub fn take(&mut self, word: &[u8]) -> bool {
        if self.peek_word() == word {
            self.pos += word.len();
            return true;
        }
        false
    }

    /// A whole number that is the next thing, if one is.
    pub fn int(&mut self) -> Option<i64> {
        let w = self.peek_word();
        if w.is_empty() || w.len() > 18 || !w.iter().enumerate().all(|(i, b)| b.is_ascii_digit() || (i == 0 && (*b == b'+' || *b == b'-') && w.len() > 1)) {
            return None;
        }
        self.pos += w.len();
        std::str::from_utf8(w).ok()?.parse().ok()
    }

    pub fn next(&mut self) -> Tok<'a> {
        self.read(0)
    }

    /// The next object, passing over words that are none; nothing at the end.
    pub fn object(&mut self) -> Option<Obj> {
        loop {
            match self.read(0) {
                Tok::Obj(o) => return Some(o),
                Tok::Op(_) => {}
                Tok::End => return None,
            }
        }
    }

    fn read(&mut self, depth: usize) -> Tok<'a> {
        self.skip_space();
        let Some(&b) = self.data.get(self.pos) else { return Tok::End };
        match b {
            b'/' => {
                self.pos += 1;
                Tok::Obj(Obj::Name(self.name().into()))
            }
            b'(' => Tok::Obj(Obj::Str(Rc::new(self.literal()))),
            b'<' if self.data.get(self.pos + 1) == Some(&b'<') => {
                self.pos += 2;
                Tok::Obj(self.dict(depth))
            }
            b'<' => Tok::Obj(Obj::Str(Rc::new(self.hex_string()))),
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_space();
                    match self.data.get(self.pos) {
                        None => break,
                        Some(b']') => {
                            self.pos += 1;
                            break;
                        }
                        _ => {}
                    }
                    if depth >= DEEPEST {
                        // Too deep to be meant: the rest is passed over where it stands.
                        self.pos += 1;
                        continue;
                    }
                    match self.read(depth + 1) {
                        Tok::Obj(o) => {
                            if items.len() < MOST {
                                items.push(o);
                            }
                        }
                        Tok::Op(_) => {}
                        Tok::End => break,
                    }
                }
                Tok::Obj(Obj::Array(Rc::new(items)))
            }
            b']' | b'{' | b'}' | b')' => {
                self.pos += 1;
                Tok::Op(&self.data[self.pos - 1..self.pos])
            }
            b'>' => {
                let n = if self.data.get(self.pos + 1) == Some(&b'>') { 2 } else { 1 };
                self.pos += n;
                Tok::Op(&self.data[self.pos - n..self.pos])
            }
            b'+' | b'-' | b'.' | b'0'..=b'9' => {
                let start = self.pos;
                match self.number() {
                    Some(n) => {
                        if let (true, Obj::Int(num)) = (self.refs, &n) {
                            // `12 0 R`: two whole numbers and the letter.
                            let after = self.pos;
                            if let Some(g) = self.int() {
                                if self.take(b"R") && (0..=u32::MAX as i64).contains(num) && (0..=u16::MAX as i64).contains(&g) {
                                    return Tok::Obj(Obj::Ref(*num as u32, g as u16));
                                }
                            }
                            self.pos = after;
                        }
                        Tok::Obj(n)
                    }
                    None => {
                        self.pos = start;
                        self.word()
                    }
                }
            }
            _ => self.word(),
        }
    }

    fn word(&mut self) -> Tok<'a> {
        let start = self.pos;
        while self.data.get(self.pos).is_some_and(|&b| is_regular(b)) {
            self.pos += 1;
        }
        if self.pos == start {
            self.pos += 1;
        }
        match &self.data[start..self.pos] {
            b"true" => Tok::Obj(Obj::Bool(true)),
            b"false" => Tok::Obj(Obj::Bool(false)),
            b"null" => Tok::Obj(Obj::Null),
            w => Tok::Op(w),
        }
    }

    fn number(&mut self) -> Option<Obj> {
        let d = self.data;
        let start = self.pos;
        let mut i = start;
        let mut neg = false;
        // Signs written twice are met in the wild; the first decides.
        while let Some(b'+' | b'-') = d.get(i) {
            neg |= d[i] == b'-' && i == start;
            i += 1;
        }
        let (mut whole, mut digits, mut real) = (0f64, 0usize, false);
        while let Some(c @ b'0'..=b'9') = d.get(i) {
            whole = whole * 10.0 + (c - b'0') as f64;
            digits += 1;
            i += 1;
        }
        if d.get(i) == Some(&b'.') {
            real = true;
            i += 1;
            let mut k = 0.1;
            while let Some(c) = d.get(i) {
                match c {
                    b'0'..=b'9' => {
                        whole += (c - b'0') as f64 * k;
                        k /= 10.0;
                        digits += 1;
                    }
                    // "1.2-3" is written by some programs for 1.2 followed by nothing.
                    b'-' => {}
                    _ => break,
                }
                i += 1;
            }
        }
        if digits == 0 {
            return None;
        }
        // A word that goes on is no number ("1a"), but for the exponent some writers add.
        if d.get(i).is_some_and(|&b| is_regular(b)) {
            return None;
        }
        self.pos = i;
        let v = if neg { -whole } else { whole };
        Some(if real || whole > 9.0e15 { Obj::Real(v) } else { Obj::Int(v as i64) })
    }

    fn name(&mut self) -> String {
        let mut out = Vec::new();
        while let Some(&b) = self.data.get(self.pos) {
            if !is_regular(b) {
                break;
            }
            self.pos += 1;
            if b == b'#' {
                if let (Some(hi), Some(lo)) = (self.data.get(self.pos).copied().and_then(hex), self.data.get(self.pos + 1).copied().and_then(hex)) {
                    out.push(hi * 16 + lo);
                    self.pos += 2;
                    continue;
                }
            }
            out.push(b);
        }
        // Names are bytes; those that are no UTF-8 are read as Latin-1, so that each still is itself.
        String::from_utf8(out).unwrap_or_else(|e| e.into_bytes().iter().map(|&b| b as char).collect())
    }

    fn literal(&mut self) -> Vec<u8> {
        let d = self.data;
        let mut out = Vec::new();
        let mut depth = 0;
        self.pos += 1;
        while let Some(&b) = d.get(self.pos) {
            self.pos += 1;
            match b {
                b'(' => {
                    depth += 1;
                    out.push(b);
                }
                b')' if depth == 0 => break,
                b')' => {
                    depth -= 1;
                    out.push(b);
                }
                b'\\' => {
                    let Some(&e) = d.get(self.pos) else { break };
                    self.pos += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut v = (e - b'0') as u32;
                            for _ in 0..2 {
                                match d.get(self.pos) {
                                    Some(c @ b'0'..=b'7') => {
                                        v = v * 8 + (c - b'0') as u32;
                                        self.pos += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(v as u8);
                        }
                        // A line that goes on.
                        b'\r' => {
                            if d.get(self.pos) == Some(&b'\n') {
                                self.pos += 1;
                            }
                        }
                        b'\n' => {}
                        other => out.push(other),
                    }
                }
                b'\r' => {
                    if d.get(self.pos) == Some(&b'\n') {
                        self.pos += 1;
                    }
                    out.push(b'\n');
                }
                _ => out.push(b),
            }
        }
        out
    }

    fn hex_string(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut half: Option<u8> = None;
        self.pos += 1;
        while let Some(&b) = self.data.get(self.pos) {
            self.pos += 1;
            if b == b'>' {
                break;
            }
            if let Some(v) = hex(b) {
                match half.take() {
                    Some(h) => out.push(h * 16 + v),
                    None => half = Some(v),
                }
            }
        }
        if let Some(h) = half {
            out.push(h * 16);
        }
        out
    }

    fn dict(&mut self, depth: usize) -> Obj {
        let mut d = Dict::default();
        if depth >= DEEPEST {
            return Obj::Null;
        }
        loop {
            self.skip_space();
            match self.data.get(self.pos) {
                None => break,
                Some(b'>') => {
                    self.pos += if self.data.get(self.pos + 1) == Some(&b'>') { 2 } else { 1 };
                    break;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let key = self.name();
                    self.skip_space();
                    // A key with nothing after it has nothing.
                    if self.data.get(self.pos) == Some(&b'>') {
                        continue;
                    }
                    let before = self.pos;
                    match self.read(depth + 1) {
                        Tok::Obj(v) => {
                            if d.0.len() < MOST && !d.has(&key) {
                                d.0.push((key.into(), v));
                            }
                        }
                        // `endobj` or `stream` where a value should be: the dictionary was never closed.
                        Tok::Op(w) if matches!(w, b"endobj" | b"stream" | b"obj") => {
                            self.pos = before;
                            break;
                        }
                        Tok::Op(_) => {}
                        Tok::End => break,
                    }
                }
                Some(_) => {
                    // Something that is no key: pass over it.
                    let before = self.pos;
                    match self.read(depth + 1) {
                        Tok::Op(w) if matches!(w, b"endobj" | b"stream" | b"obj") => {
                            self.pos = before;
                            break;
                        }
                        Tok::End => break,
                        _ => {}
                    }
                }
            }
        }
        Obj::Dict(Rc::new(d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(s: &[u8]) -> Obj {
        Lexer::new(s, 0, true).object().unwrap_or(Obj::Null)
    }

    #[test]
    fn every_kind_of_object_is_read() {
        // PDF 32000-1, 7.3: booleans, numbers, strings, names, arrays, dictionaries, null, references.
        assert_eq!(read(b"true"), Obj::Bool(true));
        assert_eq!(read(b" null "), Obj::Null);
        assert_eq!((read(b"123"), read(b"-17"), read(b"+5")), (Obj::Int(123), Obj::Int(-17), Obj::Int(5)));
        assert_eq!((read(b"34.5"), read(b"-.002"), read(b"4."), read(b"--3")), (Obj::Real(34.5), Obj::Real(-0.002), Obj::Real(4.0), Obj::Int(-3)));
        // 7.3.4.2: escapes, balanced parentheses, octal codes of one to three digits, lines that go on.
        assert_eq!(read(b"(a\\(b\\)c (nested (twice)) \\101\\7x\\0053 new\\nline\\\r\nsame \\q)").bytes().unwrap(), b"a(b)c (nested (twice)) A\x07x\x053 new\nlinesame q");
        assert_eq!(read(b"(one\r\ntwo\rthree)").bytes().unwrap(), b"one\ntwo\nthree");
        // 7.3.4.3: hexadecimal, white space ignored, an odd last digit is followed by a nought.
        assert_eq!(read(b"<48 65 6C6c 6F7>").bytes().unwrap(), b"Hello\x70");
        // 7.3.5: a name's #xx are bytes.
        assert_eq!(read(b"/A#20B#2Fc").name(), Some("A B/c"));
        assert_eq!(read(b"/ "), Obj::Name("".into()));
        let a = read(b"[1 0 R 2 3.5 (s) /N [null] << /K 7 >>]");
        let a = a.array().unwrap();
        assert_eq!((a.len(), &a[0], &a[1], a[5].array().unwrap().len()), (7, &Obj::Ref(1, 0), &Obj::Int(2), 1));
        assert_eq!(a[6].dict().unwrap().get("K"), Some(&Obj::Int(7)));
        let d = read(b"<< /Type /Page /Kids [3 0 R 4 0 R] /Count 2 /Sub << /A (x) >> /Empty >>");
        let d = d.dict().unwrap();
        assert!(d.is("Type", "Page") && d.get("Kids").unwrap().array().unwrap()[1] == Obj::Ref(4, 0) && d.get("Sub").unwrap().dict().unwrap().has("A"));
        // In a content stream two numbers and an R are two numbers and an operator.
        let mut l = Lexer::new(b"1 0 R", 0, false);
        assert_eq!((l.next(), l.next(), l.next(), l.next()), (Tok::Obj(Obj::Int(1)), Tok::Obj(Obj::Int(0)), Tok::Op(b"R"), Tok::End));
    }

    #[test]
    fn text_strings_are_read_in_their_encodings() {
        // 7.9.2.2: UTF-16BE with a byte order mark, or PDFDocEncoding.
        assert_eq!(text(b"\xFE\xFF\x00H\x00i\x20\x14"), "Hi\u{2014}");
        assert_eq!(text(b"caf\xE9 \x84 \x92"), "café \u{2014} \u{2122}");
        assert_eq!(text(b"\xEF\xBB\xBFna\xC3\xAFve"), "naïve");
    }

    #[test]
    fn what_is_broken_or_endless_is_read_without_harm() {
        // Nesting deeper than anything means, unclosed strings and dictionaries, and stray closers.
        let deep = [vec![b'['; 100_000], vec![b']'; 100_000]].concat();
        assert!(read(&deep).array().is_some());
        let deep: Vec<u8> = b"<</A ".iter().copied().cycle().take(500_000).collect();
        assert!(read(&deep).dict().is_some());
        assert_eq!(read(b"(never closed").bytes().unwrap(), b"never closed");
        assert_eq!(read(b"<41 42").bytes().unwrap(), b"AB");
        assert!(read(b"<< /A 1 /B ").dict().unwrap().has("A"));
        assert!(read(b"[1 2").array().unwrap().len() == 2);
        assert_eq!(read(b"] ) > }"), Obj::Null);
        assert!(matches!(read(b"99999999999999999999999999"), Obj::Real(v) if (v / 1e26 - 1.0).abs() < 1e-9));
        let mut l = Lexer::new(b"<< /Length 5 endobj", 0, true);
        assert!(l.object().unwrap().dict().unwrap().get("Length") == Some(&Obj::Int(5)) && l.take(b"endobj"));
    }
}
