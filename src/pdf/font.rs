//! Fonts (PDF 32000-1, chapter 9): which glyph a code of a string stands for, how wide it is,
//! what its outline is, and what character it is to someone copying the text.

use super::cff::Cff;
use super::file::File;
use super::names::{self, lookup};
use super::object::{Dict, Lexer, Obj, Tok};
use super::sfnt::Sfnt;
use super::type1::Type1;
use crate::font::Fonts;
use crate::map::HashMap;
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

pub type P = (f32, f32);

/// A step of an outline. Glyphs are kept in units of the em, y upwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(P),
    Line(P),
    Quad(P, P),
    Cubic(P, P, P),
    Close,
}

enum Program {
    None,
    TrueType(Sfnt),
    Cff(Cff),
    Type1(Type1),
}

/// A font whose glyphs are pieces of page content.
pub struct Type3 {
    pub matrix: [f32; 6],
    pub procs: Obj,
    pub resources: Obj,
}

/// One code of a string shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Char {
    pub code: u32,
    pub cid: u32,
    /// How far it moves the pen, in units of the em.
    pub width: f32,
    /// A space written as one byte: word spacing is added to it.
    pub space: bool,
}

/// How the bytes of a string are split into codes when a predefined CMap is named and not at hand.
#[derive(Clone, Copy, Default, PartialEq)]
enum Lead {
    #[default]
    Two,
    ShiftJis,
    High,
}

/// A CMap (9.7.5): which bytes make a code, and the CID of each.
#[derive(Default)]
pub struct CMap {
    spaces: Vec<(u32, u32, u8)>,
    ranges: Vec<(u32, u32, u32)>,
    singles: HashMap<u32, u32>,
    pub vertical: bool,
    identity: bool,
    /// The codes are Unicode themselves (the `UCS2` and `UTF16` CMaps).
    unicode: bool,
    lead: Lead,
}

impl CMap {
    fn named(&mut self, name: &str) {
        self.vertical = name.ends_with("-V");
        if name.starts_with("Identity") {
            self.identity = true;
        } else if name.contains("UCS2") || name.contains("UTF16") {
            self.unicode = true;
        } else if name.contains("RKSJ") {
            self.lead = Lead::ShiftJis;
        } else if ["EUC", "GBK", "B5", "ETen", "HK", "UHC", "GBpc", "KSCpc", "CNS"].iter().any(|k| name.contains(k)) {
            self.lead = Lead::High;
        }
    }

    /// The code at `i` of a string, and how many bytes it is.
    fn next(&self, s: &[u8], i: usize) -> (u32, usize) {
        let left = s.len() - i;
        let be = |n: usize| s[i..i + n].iter().fold(0u32, |v, &b| v << 8 | b as u32);
        if self.spaces.is_empty() {
            let n = match self.lead {
                Lead::Two => 2,
                Lead::ShiftJis => 1 + matches!(s[i], 0x81..=0x9F | 0xE0..=0xFC) as usize,
                Lead::High => 1 + (s[i] >= 0x81) as usize,
            }
            .min(left);
            return (be(n), n);
        }
        for n in 1..=left.min(4) {
            let code = be(n);
            if self.spaces.iter().any(|sp| sp.2 as usize == n && code >= sp.0 && code <= sp.1) {
                return (code, n);
            }
        }
        let n = (self.spaces.iter().map(|s| s.2).min().unwrap_or(1) as usize).clamp(1, left);
        (be(n), n)
    }

    fn cid(&self, code: u32) -> u32 {
        if let Some(&c) = self.singles.get(&code) {
            return c;
        }
        let i = self.ranges.partition_point(|r| r.1 < code);
        match self.ranges.get(i) {
            Some(r) if r.0 <= code => r.2 + (code - r.0),
            _ if self.identity || self.unicode || (self.ranges.is_empty() && self.singles.is_empty()) => code,
            _ => 0,
        }
    }
}

/// A ToUnicode CMap (9.10.3): the text each code stands for.
#[derive(Default)]
pub struct ToUnicode {
    singles: HashMap<u32, String>,
    ranges: Vec<(u32, u32, Vec<u16>)>,
}

impl ToUnicode {
    fn get(&self, code: u32, out: &mut String) -> bool {
        if let Some(s) = self.singles.get(&code) {
            out.push_str(s);
            return !s.is_empty();
        }
        let i = self.ranges.partition_point(|r| r.1 < code);
        match self.ranges.get(i) {
            Some(r) if r.0 <= code && !r.2.is_empty() => {
                let mut units = r.2.clone();
                let last = units.len() - 1;
                units[last] = units[last].wrapping_add((code - r.0) as u16);
                out.push_str(&String::from_utf16_lossy(&units));
                true
            }
            _ => false,
        }
    }
}

fn code_of(o: &Obj) -> Option<(u32, u8)> {
    let b = o.bytes()?;
    (!b.is_empty() && b.len() <= 4).then(|| (b.iter().fold(0u32, |v, &x| v << 8 | x as u32), b.len() as u8))
}

fn utf16(o: &Obj) -> Option<Vec<u16>> {
    let b = o.bytes()?;
    Some(if b.len() == 1 { vec![b[0] as u16] } else { b.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]])).collect() })
}

/// Read a CMap file: the parts that say which codes there are, their CIDs, and their text.
fn parse_cmap(data: &[u8], cmap: &mut CMap, uni: &mut ToUnicode) {
    let mut lx = Lexer::new(data, 0, false);
    let mut args: Vec<Obj> = Vec::new();
    let mut entries = 0usize;
    for _ in 0..4_000_000 {
        match lx.next() {
            Tok::End => break,
            Tok::Obj(o) => {
                if args.len() < 4096 {
                    args.push(o);
                }
            }
            Tok::Op(op) => {
                entries += args.len();
                if entries > 3_000_000 {
                    break;
                }
                match op {
                    b"endcodespacerange" => {
                        for p in args.chunks_exact(2) {
                            if let (Some((lo, n)), Some((hi, _))) = (code_of(&p[0]), code_of(&p[1])) {
                                cmap.spaces.push((lo, hi, n));
                            }
                        }
                    }
                    b"endcidrange" => {
                        for p in args.chunks_exact(3) {
                            if let (Some((lo, _)), Some((hi, _)), Some(cid)) = (code_of(&p[0]), code_of(&p[1]), p[2].int()) {
                                cmap.ranges.push((lo, hi.max(lo), cid.clamp(0, 0xFFFF_FFFF) as u32));
                            }
                        }
                    }
                    b"endcidchar" => {
                        for p in args.chunks_exact(2) {
                            if let (Some((code, _)), Some(cid)) = (code_of(&p[0]), p[1].int()) {
                                cmap.singles.insert(code, cid.clamp(0, 0xFFFF_FFFF) as u32);
                            }
                        }
                    }
                    b"endbfchar" => {
                        for p in args.chunks_exact(2) {
                            if let Some((code, _)) = code_of(&p[0]) {
                                let text = match &p[1] {
                                    Obj::Name(n) => name_unicode(n),
                                    other => utf16(other).map(|u| String::from_utf16_lossy(&u)),
                                };
                                if let Some(text) = text {
                                    uni.singles.insert(code, text);
                                }
                            }
                        }
                    }
                    b"endbfrange" => {
                        for p in args.chunks_exact(3) {
                            let (Some((lo, _)), Some((hi, _))) = (code_of(&p[0]), code_of(&p[1])) else { continue };
                            match &p[2] {
                                Obj::Array(a) => {
                                    for (k, o) in a.iter().enumerate().take(hi.saturating_sub(lo) as usize + 1) {
                                        if let Some(u) = utf16(o) {
                                            uni.singles.insert(lo + k as u32, String::from_utf16_lossy(&u));
                                        }
                                    }
                                }
                                other => {
                                    if let Some(u) = utf16(other) {
                                        uni.ranges.push((lo, hi.max(lo), u));
                                    }
                                }
                            }
                        }
                    }
                    b"usecmap" => {
                        if let Some(n) = args.last().and_then(|o| o.name()) {
                            cmap.named(n);
                        }
                    }
                    b"def" => {
                        if let [.., key, v] = &args[..] {
                            if key.name() == Some("WMode") {
                                cmap.vertical = v.int() == Some(1);
                            }
                        }
                    }
                    _ => {}
                }
                args.clear();
            }
        }
    }
    cmap.ranges.sort_by_key(|r| r.0);
    uni.ranges.sort_by_key(|r| r.0);
}

/// The text a glyph's name stands for, by the rules of the Adobe Glyph List: `Aacute`, `f_i`,
/// `uni0041`, `u1F600`, `a.small`.
pub fn name_unicode(name: &str) -> Option<String> {
    let base = name.split('.').next().filter(|b| !b.is_empty())?;
    let mut out = String::new();
    let hex = |s: &str| u32::from_str_radix(s, 16).ok().and_then(char::from_u32);
    for part in base.split('_') {
        if let Some(codes) = lookup(names::AGL, part).or_else(|| lookup(names::ZAPF, part)) {
            out.extend(codes.split('_').filter_map(hex));
        } else if let Some(h) = part.strip_prefix("uni").filter(|h| !h.is_empty() && h.len() % 4 == 0 && h.bytes().all(|b| b.is_ascii_hexdigit())) {
            out.extend((0..h.len() / 4).filter_map(|i| hex(&h[i * 4..i * 4 + 4])));
        } else if let Some(c) = part.strip_prefix('u').filter(|h| (4..=6).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(hex) {
            out.push(c);
        } else {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

pub struct Font {
    program: Program,
    pub type3: Option<Type3>,
    composite: bool,
    cmap: CMap,
    pub vertical: bool,
    /// The glyph name of each code of a simple font.
    names: Vec<Option<Rc<str>>>,
    has_encoding: bool,
    symbolic: bool,
    /// The width of each code of a simple font.
    widths: Vec<f32>,
    dw: f32,
    w: HashMap<u32, f32>,
    w_ranges: Vec<(u32, u32, f32)>,
    /// For writing downwards: how far up the glyph's origin is, and how far each glyph moves the pen.
    pub dw2: (f32, f32),
    cid_to_gid: Option<Vec<u8>>,
    to_unicode: Option<ToUnicode>,
    codes_are_text: bool,
    /// Its CIDs are glyphs of a font that is not in the file.
    by_glyph: bool,
    /// What to look for among the system's fonts when the file brings none.
    family: Vec<String>,
    weight: u16,
    italic: bool,
    /// The character maps of a TrueType font: Windows Unicode, Macintosh, Windows symbol, any.
    maps: [Option<usize>; 4],
    outlines: RefCell<HashMap<u32, Option<Rc<Vec<Seg>>>>>,
    reverse: OnceCell<HashMap<u32, u32>>,
    /// The code of each character, for writing with a simple font, and its width.
    codes: OnceCell<HashMap<char, (u8, f32)>>,
}

fn table(name: &str) -> Option<&'static [&'static str; 256]> {
    match name {
        "WinAnsiEncoding" => Some(&names::WIN_ANSI),
        "MacRomanEncoding" => Some(&names::MAC_ROMAN),
        "MacExpertEncoding" => Some(&names::MAC_EXPERT),
        "StandardEncoding" => Some(&names::STANDARD),
        _ => None,
    }
}

fn sniff(data: Vec<u8>) -> Program {
    if data.starts_with(b"OTTO") || data.starts_with(&[0, 1, 0, 0]) || data.starts_with(b"true") || data.starts_with(b"ttcf") {
        let Some(s) = Sfnt::parse(data) else { return Program::None };
        if s.has_glyf() {
            return Program::TrueType(s);
        }
        return s.table(b"CFF ").and_then(|t| Cff::parse(t.to_vec())).map_or(Program::None, Program::Cff);
    }
    if data.first() == Some(&1) && data.get(2).is_some_and(|&h| h >= 4) && !data.starts_with(b"\x01\x00\x00\x00") {
        if let Some(c) = Cff::parse(data.clone()) {
            return Program::Cff(c);
        }
    }
    Type1::parse(&data).map_or(Program::None, Program::Type1)
}

impl Font {
    pub fn load(file: &File, dict: &Dict) -> Font {
        let mut f = Font {
            program: Program::None,
            type3: None,
            composite: false,
            cmap: CMap::default(),
            vertical: false,
            names: vec![None; 256],
            has_encoding: false,
            symbolic: false,
            widths: vec![f32::NAN; 256],
            dw: 1.0,
            w: HashMap::default(),
            w_ranges: Vec::new(),
            dw2: (0.88, -1.0),
            cid_to_gid: None,
            to_unicode: None,
            codes_are_text: false,
            by_glyph: false,
            family: Vec::new(),
            weight: 400,
            italic: false,
            maps: [None; 4],
            outlines: RefCell::new(HashMap::default()),
            reverse: OnceCell::new(),
            codes: OnceCell::new(),
        };
        if let Some(s) = file.at(dict, "ToUnicode").stream() {
            let (mut none, mut uni) = (CMap::default(), ToUnicode::default());
            parse_cmap(&file.stream_bytes(s), &mut none, &mut uni);
            f.to_unicode = Some(uni).filter(|u| !u.singles.is_empty() || !u.ranges.is_empty());
        }
        // Named rather than written out, it says that the codes are the characters.
        f.codes_are_text = file.at(dict, "ToUnicode").name().is_some_and(|n| n.starts_with("Identity"));
        let base = file.at(dict, "BaseFont").name().unwrap_or("").to_string();
        if file.at(dict, "Subtype").name() == Some("Type0") {
            f.load_composite(file, dict, &base);
        } else {
            f.load_simple(file, dict, &base);
        }
        f
    }

    fn load_program(&mut self, file: &File, desc: &Dict) {
        for key in ["FontFile2", "FontFile3", "FontFile"] {
            if let Some(s) = file.at(desc, key).stream() {
                self.program = sniff(file.stream_bytes(s));
                if !matches!(self.program, Program::None) {
                    break;
                }
            }
        }
        if let Program::TrueType(s) = &self.program {
            let maps = s.cmaps();
            let find = |p: u16, e: u16| maps.iter().find(|c| c.0 == p && c.1 == e).map(|c| c.2);
            let unicode = find(3, 1).or(find(3, 10)).or(maps.iter().find(|c| c.0 == 0).map(|c| c.2));
            self.maps = [unicode, find(1, 0), find(3, 0), maps.first().map(|c| c.2)];
        }
    }

    /// What kind of face it is, by its name and what its descriptor says: for finding a stand-in.
    fn style(&mut self, file: &File, base: &str, desc: Option<&Dict>) -> Option<&'static str> {
        let flags = desc.map_or(0, |d| file.at(d, "Flags").int().unwrap_or(0));
        let plain = base.split_once('+').filter(|(tag, _)| tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase())).map_or(base, |p| p.1);
        let low = plain.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
        let heavy = desc.is_some_and(|d| file.at(d, "FontWeight").num().is_some_and(|w| w >= 600.0));
        let bold = has(&["bold", "black", "heavy", "demi"]) || heavy || flags & (1 << 18) != 0;
        self.weight = if bold { 700 } else { 400 };
        self.italic = has(&["italic", "oblique"]) || flags & 64 != 0;
        let stem = plain.split([',', '-']).next().unwrap_or("").trim_end_matches("MT").trim_end_matches("PS");
        let (times, helvetica, courier) = (has(&["times", "nimbusrom"]), has(&["helvetica", "arial", "nimbussan"]), has(&["courier", "nimbusmon"]));
        let (symbol, zapf) = (low == "symbol" || low.starts_with("symbol,"), low.starts_with("zapfdingbats"));
        let mut family: Vec<String> = Vec::new();
        if symbol {
            family.extend(["Times New Roman".into(), "Segoe UI Symbol".into()]);
        } else if zapf {
            family.push("Segoe UI Symbol".into());
        } else if times {
            family.extend(["Times New Roman".into(), "Liberation Serif".into()]);
        } else if helvetica {
            family.extend(["Arial".into(), "Liberation Sans".into(), "Helvetica".into()]);
        } else if courier {
            family.extend(["Courier New".into(), "Liberation Mono".into()]);
        } else if !stem.is_empty() {
            // `ComicSansMS` is `Comic Sans MS` to the system.
            let mut spaced = String::new();
            let b = stem.as_bytes();
            for (i, &c) in b.iter().enumerate() {
                if i > 0 && c.is_ascii_uppercase() && (b[i - 1].is_ascii_lowercase() || b.get(i + 1).is_some_and(|n| n.is_ascii_lowercase())) {
                    spaced.push(' ');
                }
                spaced.push(c as char);
            }
            family.push(stem.to_string());
            if spaced != stem {
                family.push(spaced);
            }
        }
        let serif = flags & 2 != 0 || times || symbol || has(&["georgia", "garamond", "cambria", "minion", "palatino", "century", "bookman", "roman"]) || (low.contains("serif") && !low.contains("sans"));
        family.push(if flags & 1 != 0 || courier || has(&["mono", "consol"]) { "monospace" } else if serif { "serif" } else { "sans-serif" }.into());
        self.family = family;
        // The fourteen fonts every reader is to know the widths of (9.6.2.2).
        match (bold, self.italic) {
            _ if symbol => Some(names::SYMBOL_WIDTHS),
            _ if zapf => Some(names::ZAPF_WIDTHS),
            _ if courier => Some(""),
            (false, _) if helvetica => Some(names::HELVETICA),
            (true, _) if helvetica => Some(names::HELVETICA_BOLD),
            (false, false) if times => Some(names::TIMES_ROMAN),
            (true, false) if times => Some(names::TIMES_BOLD),
            (false, true) if times => Some(names::TIMES_ITALIC),
            (true, true) if times => Some(names::TIMES_BOLD_ITALIC),
            _ => None,
        }
    }

    fn load_simple(&mut self, file: &File, dict: &Dict, base: &str) {
        let subtype = file.at(dict, "Subtype");
        let subtype = subtype.name().unwrap_or("");
        let desc = file.at(dict, "FontDescriptor");
        let desc = desc.dict();
        let flags = desc.map_or(0, |d| file.at(d, "Flags").int().unwrap_or(0));
        if subtype == "Type3" {
            let m = file.at(dict, "FontMatrix").nums();
            let matrix = if m.len() == 6 { [m[0], m[1], m[2], m[3], m[4], m[5]] } else { [0.001, 0.0, 0.0, 0.001, 0.0, 0.0] };
            self.type3 = Some(Type3 { matrix, procs: file.at(dict, "CharProcs"), resources: file.at(dict, "Resources") });
        } else if let Some(d) = desc {
            self.load_program(file, d);
        }
        let std = self.style(file, base, desc);
        let low = base.to_ascii_lowercase();
        let (symbol, zapf) = (std.is_some_and(|s| std::ptr::eq(s, names::SYMBOL_WIDTHS)), low.contains("zapfdingbats"));
        self.symbolic = if desc.is_some() { flags & 4 != 0 && flags & 32 == 0 } else { symbol || zapf };
        // The encoding (9.6.6): a table by name, or the font's own, with changes on top.
        let enc = file.at(dict, "Encoding");
        let (named, changes) = match &enc {
            Obj::Name(n) => (table(n), Obj::Null),
            Obj::Dict(d) => (file.at(d, "BaseEncoding").name().and_then(table), file.at(d, "Differences")),
            _ => (None, Obj::Null),
        };
        self.has_encoding = named.is_some() || changes.array().is_some();
        let fill = |names: &mut Vec<Option<Rc<str>>>, t: &[&str; 256]| t.iter().enumerate().filter(|e| !e.1.is_empty()).for_each(|(i, n)| names[i] = Some((*n).into()));
        match named {
            Some(t) => fill(&mut self.names, t),
            None => match &self.program {
                Program::Type1(t) => match &t.encoding {
                    Some(own) => own.iter().enumerate().filter(|e| !e.1.is_empty()).for_each(|(i, n)| self.names[i] = Some(n[..].into())),
                    None => fill(&mut self.names, &names::STANDARD),
                },
                Program::Cff(c) if !c.cid_keyed => {
                    for code in 0..256 {
                        let name = c.name(c.encoding[code] as u32);
                        if c.encoding[code] != 0 && !name.is_empty() {
                            self.names[code] = Some(name.into());
                        }
                    }
                }
                Program::Cff(_) => {}
                Program::TrueType(_) if self.symbolic => {}
                Program::TrueType(_) => fill(&mut self.names, &names::WIN_ANSI),
                Program::None if symbol => fill(&mut self.names, &names::SYMBOL),
                Program::None if zapf => fill(&mut self.names, &names::ZAPF_DINGBATS),
                Program::None if self.type3.is_some() => {}
                Program::None if subtype == "TrueType" => fill(&mut self.names, &names::WIN_ANSI),
                Program::None => fill(&mut self.names, &names::STANDARD),
            },
        }
        let mut code = 0usize;
        for o in changes.array().unwrap_or(&[]) {
            match file.resolve(o) {
                Obj::Int(n) => code = n.clamp(0, 256) as usize,
                Obj::Name(n) => {
                    if code < 256 {
                        self.names[code] = Some(n);
                    }
                    code += 1;
                }
                _ => {}
            }
        }
        // The widths (9.6.2 and 9.6.5): the list; else what is known of the font; else its own.
        let unit = self.type3.as_ref().map_or(0.001, |t| t.matrix[0].abs());
        let first = file.at(dict, "FirstChar").int().unwrap_or(0);
        let listed = file.at(dict, "Widths");
        for (i, w) in listed.array().unwrap_or(&[]).iter().enumerate().take(256) {
            if let (Ok(code), Some(w)) = (usize::try_from(first + i as i64), file.resolve(w).num()) {
                if code < 256 {
                    self.widths[code] = w * unit;
                }
            }
        }
        let missing = desc.and_then(|d| file.at(d, "MissingWidth").num()).unwrap_or(0.0) * 0.001;
        let own = listed.array().is_none();
        for code in 0..256 {
            if !self.widths[code].is_nan() {
                continue;
            }
            let known = match (&self.program, std, &self.names[code]) {
                (Program::None, Some(""), _) => Some(0.6),
                (Program::None, Some(t), Some(n)) => lookup(t, n).and_then(|w| w.parse::<f32>().ok()).map(|w| w * 0.001),
                (Program::None, ..) => None,
                _ if own => self.program_width(code as u32),
                _ => None,
            };
            self.widths[code] = known.unwrap_or(if missing > 0.0 || !matches!(self.program, Program::None) || self.type3.is_some() { missing } else { 0.5 });
        }
    }

    fn load_composite(&mut self, file: &File, dict: &Dict, base: &str) {
        self.composite = true;
        match file.at(dict, "Encoding") {
            Obj::Name(n) => self.cmap.named(&n),
            Obj::Stream(s) => {
                if let Some(n) = file.at(&s.dict, "UseCMap").name() {
                    self.cmap.named(n);
                }
                let mut text = ToUnicode::default();
                parse_cmap(&file.stream_bytes(&s), &mut self.cmap, &mut text);
                if self.cmap.singles.is_empty() && self.cmap.ranges.is_empty() {
                    // Written with the operators for text, it is CIDs that are meant.
                    self.cmap.singles.extend(text.singles.iter().filter_map(|(code, t)| Some((*code, t.encode_utf16().next()? as u32))));
                    self.cmap.ranges.extend(text.ranges.iter().filter_map(|(lo, hi, t)| Some((*lo, *hi, *t.last()? as u32))));
                }
                if file.at(&s.dict, "WMode").int() == Some(1) {
                    self.cmap.vertical = true;
                }
            }
            _ => self.cmap.identity = true,
        }
        self.vertical = self.cmap.vertical;
        let kids = file.at(dict, "DescendantFonts");
        let kid = kids.array().and_then(|a| a.first()).map(|o| file.resolve(o)).unwrap_or(Obj::Null);
        let Some(kid) = kid.dict() else { return };
        let desc = file.at(kid, "FontDescriptor");
        if let Some(d) = desc.dict() {
            self.load_program(file, d);
        }
        self.style(file, if base.is_empty() { file.at(kid, "BaseFont").name().unwrap_or("").to_string() } else { base.to_string() }.as_str(), desc.dict());
        let info = file.at(kid, "CIDSystemInfo");
        self.by_glyph = matches!(self.program, Program::None) && file.at(kid, "Subtype").name() == Some("CIDFontType2") && info.dict().is_none_or(|d| file.at(d, "Ordering").bytes().is_none_or(|o| o == b"Identity"));
        self.dw = file.at(kid, "DW").num().unwrap_or(1000.0) * 0.001;
        if let [v, w] = file.at(kid, "DW2").nums()[..] {
            self.dw2 = (v * 0.001, w * 0.001);
        }
        // `W` (9.7.4.3): `c [w1 w2 …]` gives widths to CIDs from c on; `c1 c2 w` one width to a run.
        let w = file.at(kid, "W");
        let w = w.array().unwrap_or(&[]);
        let mut i = 0;
        while i + 1 < w.len() && self.w.len() < 1 << 20 && self.w_ranges.len() < 1 << 20 {
            let Some(first) = file.resolve(&w[i]).int().and_then(|c| u32::try_from(c).ok()) else { break };
            match file.resolve(&w[i + 1]) {
                Obj::Array(list) => {
                    for (k, o) in list.iter().enumerate().take(65536) {
                        if let Some(v) = file.resolve(o).num() {
                            self.w.insert(first + k as u32, v * 0.001);
                        }
                    }
                    i += 2;
                }
                last => {
                    if let (Some(last), Some(v)) = (last.int().and_then(|c| u32::try_from(c).ok()), w.get(i + 2).and_then(|o| file.resolve(o).num())) {
                        self.w_ranges.push((first, last.max(first), v * 0.001));
                    }
                    i += 3;
                }
            }
        }
        if let Some(s) = file.at(kid, "CIDToGIDMap").stream() {
            self.cid_to_gid = Some(file.stream_bytes(s));
        }
    }

    /// The width the font's own program gives a code, when the file says none.
    fn program_width(&self, code: u32) -> Option<f32> {
        let mut scratch = Vec::new();
        match &self.program {
            Program::TrueType(s) => s.advance(self.truetype_glyph(s, code)).map(|w| w / s.upm),
            Program::Cff(c) => c.outline(self.cff_glyph(c, code), &mut scratch).map(|w| w * c.matrix[0]),
            Program::Type1(t) => t.outline(self.names[code as usize].as_deref().unwrap_or(".notdef"), &mut scratch).map(|w| w * t.matrix[0]),
            Program::None => None,
        }
    }

    /// The codes of a string, with their widths.
    pub fn chars(&self, s: &[u8], out: &mut Vec<Char>) {
        if !self.composite {
            out.extend(s.iter().map(|&b| Char { code: b as u32, cid: b as u32, width: self.widths[b as usize], space: b == 32 }));
            return;
        }
        let mut i = 0;
        while i < s.len() {
            let (code, n) = self.cmap.next(s, i);
            i += n;
            let cid = self.cmap.cid(code);
            let width = self.w.get(&cid).copied().or_else(|| self.w_ranges.iter().find(|r| r.0 <= cid && cid <= r.1).map(|r| r.2)).unwrap_or(self.dw);
            out.push(Char { code, cid, width, space: n == 1 && code == 32 });
        }
    }

    /// Which glyph of a TrueType font a code of a simple font is (9.6.6.4).
    fn truetype_glyph(&self, s: &Sfnt, code: u32) -> u32 {
        let [unicode, mac, symbol, any] = self.maps;
        let name = self.names.get(code as usize).and_then(|n| n.as_deref());
        if let (Some(name), true) = (name, !self.symbolic || self.has_encoding) {
            if let Some(map) = unicode {
                let found = name_unicode(name).and_then(|u| u.chars().next()).map_or(0, |c| s.lookup(map, c as u32));
                if found != 0 {
                    return found;
                }
            }
            if let Some(map) = mac {
                let found = names::MAC_ROMAN.iter().position(|n| *n == name).map_or(0, |c| s.lookup(map, c as u32));
                if found != 0 {
                    return found;
                }
            }
        }
        if let Some(map) = symbol {
            if let Some(found) = [0, 0xF000, 0xF100, 0xF200].iter().map(|base| s.lookup(map, base + code)).find(|&g| g != 0) {
                return found;
            }
        }
        if let Some(found) = mac.map(|map| s.lookup(map, code)).filter(|&g| g != 0) {
            return found;
        }
        if let Some(found) = unicode.or(any).map(|map| s.lookup(map, code)).filter(|&g| g != 0) {
            return found;
        }
        if let (Some(name), true) = (name, !self.symbolic || self.has_encoding) {
            if let Some(found) = s.by_name(name, any.is_none()) {
                return found;
            }
        }
        // No character map at all: the code is taken for the glyph.
        if any.is_none() && (code as usize) < s.glyphs { code } else { 0 }
    }

    fn cff_glyph(&self, c: &Cff, code: u32) -> u32 {
        if c.cid_keyed {
            return code;
        }
        match self.names.get(code as usize).and_then(|n| n.as_deref()) {
            Some(name) => c.by_name(name).unwrap_or(0),
            None => c.encoding.get(code as usize).map_or(0, |&g| g as u32),
        }
    }

    /// The glyph of a CID in a TrueType font (9.7.4.2).
    fn cid_glyph(&self, s: &Sfnt, ch: &Char) -> u32 {
        if self.cmap.unicode && self.cid_to_gid.is_none() {
            return self.maps[0].map_or(0, |map| s.lookup(map, ch.code));
        }
        self.mapped(ch.cid).unwrap_or(ch.cid)
    }

    /// The glyph the file's own map from CIDs says, where it has one.
    fn mapped(&self, cid: u32) -> Option<u32> {
        let at = cid as usize * 2;
        self.cid_to_gid.as_ref().map(|map| map.get(at..at + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]) as u32))
    }

    /// The outline of a character, in units of the em; nothing for one that draws nothing.
    pub fn outline(&self, ch: &Char, fonts: &mut Fonts) -> Option<Rc<Vec<Seg>>> {
        if let Some(known) = self.outlines.borrow().get(&ch.code) {
            return known.clone();
        }
        let made = self.make(ch, Some(fonts)).filter(|s| !s.is_empty()).map(Rc::new);
        let mut all = self.outlines.borrow_mut();
        if all.len() < 20_000 {
            all.insert(ch.code, made.clone());
        }
        made
    }

    fn make(&self, ch: &Char, fonts: Option<&mut Fonts>) -> Option<Vec<Seg>> {
        let mut segs = Vec::new();
        let m = match &self.program {
            Program::TrueType(s) => {
                s.outline(if self.composite { self.cid_glyph(s, ch) } else { self.truetype_glyph(s, ch.code) }, &mut segs);
                [1.0 / s.upm, 0.0, 0.0, 1.0 / s.upm, 0.0, 0.0]
            }
            Program::Cff(c) => {
                c.outline(if self.composite { self.mapped(ch.cid).unwrap_or_else(|| c.by_cid(ch.cid)) } else { self.cff_glyph(c, ch.code) }, &mut segs);
                c.matrix
            }
            Program::Type1(t) => {
                let name = if self.composite { t.order.get(ch.cid as usize).map(|n| &n[..]) } else { self.names.get(ch.code as usize).and_then(|n| n.as_deref()) }.filter(|n| t.has(n)).unwrap_or(".notdef");
                t.outline(name, &mut segs);
                t.matrix
            }
            Program::None => return self.stand_in(ch, fonts?),
        };
        let to = |p: P| (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5]);
        for s in &mut segs {
            *s = match *s {
                Seg::Move(p) => Seg::Move(to(p)),
                Seg::Line(p) => Seg::Line(to(p)),
                Seg::Quad(c, p) => Seg::Quad(to(c), to(p)),
                Seg::Cubic(a, b, p) => Seg::Cubic(to(a), to(b), to(p)),
                Seg::Close => Seg::Close,
            };
        }
        Some(segs)
    }

    /// The code that shows a character in a simple font, and how wide it is to an em; none if the
    /// font has no such character, or the part of it that is in the file has not.
    pub fn code(&self, c: char) -> Option<(u8, f32)> {
        if self.composite || self.type3.is_some() {
            return None;
        }
        let codes = self.codes.get_or_init(|| {
            let mut out = HashMap::default();
            for code in 0..=255u8 {
                let ch = Char { code: code as u32, cid: code as u32, width: self.widths[code as usize], space: code == 32 };
                let mut said = String::new();
                self.unicode(&ch, &mut said);
                let mut all = said.chars();
                let (Some(c), None) = (all.next(), all.next()) else { continue };
                let there = c == ' ' || matches!(self.program, Program::None) || self.make(&ch, None).is_some_and(|s| !s.is_empty());
                if there && ch.width > 0.0 {
                    out.entry(c).or_insert((code, ch.width));
                }
            }
            out
        });
        // A space that does not break is as wide as one that does.
        codes.get(&c).or_else(|| codes.get(&' ').filter(|_| c == '\u{A0}')).copied()
    }

    /// A glyph of one of the system's fonts for a font the file does not bring, made no wider
    /// than the file says the glyph is.
    fn stand_in(&self, ch: &Char, fonts: &mut Fonts) -> Option<Vec<Seg>> {
        let mut text = String::new();
        self.unicode(ch, &mut text);
        if text.trim().is_empty() || self.type3.is_some() {
            return None;
        }
        let stack = fonts.resolve(&self.family, self.weight, self.italic);
        let mut lines = Vec::new();
        let wide = fonts.shape(stack, 1.0, &text, (0.0, 0.0), 0.0, 256.0, &mut lines, &mut Vec::new());
        let squeeze = if ch.width > 0.0 && wide > ch.width * 1.02 { (ch.width / wide).max(0.5) } else { 1.0 };
        let mut segs = Vec::new();
        for (points, _) in &lines {
            for (i, p) in points.iter().enumerate() {
                let at = (p.0 * squeeze, -p.1);
                segs.push(if i == 0 { Seg::Move(at) } else { Seg::Line(at) });
            }
            segs.push(Seg::Close);
        }
        Some(segs)
    }

    /// The piece of content that draws a code of a Type 3 font.
    pub fn glyph_proc(&self, file: &File, code: u32) -> Obj {
        let (Some(t), Some(Some(name))) = (&self.type3, self.names.get(code as usize)) else { return Obj::Null };
        t.procs.dict().map_or(Obj::Null, |d| file.at(d, name))
    }

    /// Which Unicode character each glyph of the font's own program is, read backwards from its character map.
    fn backwards(&self, s: &Sfnt) -> &HashMap<u32, u32> {
        self.reverse.get_or_init(|| {
            let mut out = HashMap::default();
            if let Some(map) = self.maps[0] {
                out.extend(s.pairs(map).into_iter().rev().map(|(code, glyph)| (glyph, code)));
            } else if let Some(map) = self.maps[2] {
                out.extend(s.pairs(map).into_iter().rev().filter(|p| (0xF020..0xF100).contains(&p.0)).map(|(code, glyph)| (glyph, code & 0xFF)));
            }
            out
        })
    }

    /// The text a character stands for (9.10.2), added to `out`.
    pub fn unicode(&self, ch: &Char, out: &mut String) {
        if self.to_unicode.as_ref().is_some_and(|u| u.get(ch.code, out)) {
            return;
        }
        let from = |s: &Sfnt, glyph: u32, out: &mut String| out.extend(self.backwards(s).get(&glyph).copied().and_then(char::from_u32));
        if !self.composite {
            match self.names.get(ch.code as usize).and_then(|n| n.as_deref()) {
                Some(name) => match name_unicode(name) {
                    Some(text) => out.push_str(&text),
                    None => {
                        if let Program::TrueType(s) = &self.program {
                            from(s, self.truetype_glyph(s, ch.code), out);
                        }
                    }
                },
                None => match &self.program {
                    Program::TrueType(s) => from(s, self.truetype_glyph(s, ch.code), out),
                    _ if self.type3.is_none() => out.extend(names::WIN_ANSI.get(ch.code as usize).and_then(|n| name_unicode(n))),
                    _ => {}
                },
            }
            return;
        }
        if self.cmap.unicode || self.codes_are_text {
            out.extend(char::from_u32(ch.code));
            return;
        }
        if self.by_glyph && self.to_unicode.is_none() {
            // Most fonts have the characters of ASCII in order from their fourth glyph on.
            out.extend((3..98).contains(&ch.cid).then(|| (ch.cid as u8 + 29) as char));
            return;
        }
        match &self.program {
            Program::TrueType(s) => from(s, self.cid_glyph(s, ch), out),
            Program::Cff(c) if !c.cid_keyed => out.extend(name_unicode(c.name(c.by_cid(ch.cid)))),
            _ => {}
        }
    }

    /// The file brings the font's glyphs itself.
    pub fn embedded(&self) -> bool {
        !matches!(self.program, Program::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_names_say_what_characters_they_are() {
        // The Adobe Glyph List specification, 2: names, ligatures, `uni` and `u` names, suffixes.
        assert_eq!(name_unicode("A").as_deref(), Some("A"));
        assert_eq!(name_unicode("Aacute").as_deref(), Some("Á"));
        assert_eq!(name_unicode("f_i").as_deref(), Some("fi"));
        assert_eq!(name_unicode("fi").as_deref(), Some("\u{FB01}"));
        assert_eq!(name_unicode("uni00410042").as_deref(), Some("AB"));
        assert_eq!(name_unicode("u1F600").as_deref(), Some("😀"));
        assert_eq!(name_unicode("a.swash").as_deref(), Some("a"));
        assert_eq!(name_unicode("Euro").as_deref(), Some("€"));
        assert_eq!(name_unicode("a20").as_deref(), Some("\u{2714}"));
        assert_eq!((name_unicode("g17"), name_unicode(".notdef"), name_unicode("")), (None, None, None));
    }

    #[test]
    fn character_maps_split_strings_into_codes_and_say_their_text() {
        // 9.7.5 and 9.10.3.
        let src = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n/WMode 1 def\n\
            2 begincodespacerange <00> <7F> <8000> <FFFF> endcodespacerange\n\
            2 begincidrange <20> <7E> 1 <8140> <817E> 500 endcidrange\n1 begincidchar <9000> 7 endcidchar\n\
            2 beginbfchar <03> <00660069> <04> /Euro endbfchar\n\
            2 beginbfrange <10> <12> <0041> <20> <21> [<0058> <D83DDE00>] endbfrange\nendcmap end end";
        let (mut cmap, mut uni) = (CMap::default(), ToUnicode::default());
        parse_cmap(src, &mut cmap, &mut uni);
        assert!(cmap.vertical);
        let s = [0x41, 0x81, 0x41, 0x90, 0x00, 0x7F, 0xFF];
        let mut codes = Vec::new();
        let mut i = 0;
        while i < s.len() {
            let (code, n) = cmap.next(&s, i);
            codes.push((code, n, cmap.cid(code)));
            i += n;
        }
        assert_eq!(codes, [(0x41, 1, 34), (0x8141, 2, 501), (0x9000, 2, 7), (0x7F, 1, 0), (0xFF, 1, 0)]);
        let text = |code: u32| {
            let mut out = String::new();
            uni.get(code, &mut out);
            out
        };
        assert_eq!((text(3), text(4), text(0x10), text(0x12), text(0x13), text(0x20), text(0x21)), ("fi".into(), "€".into(), "A".into(), "C".into(), String::new(), "X".into(), "😀".into()));
        // The CMaps known by name: two bytes to a code, the code itself the CID.
        let mut named = CMap::default();
        named.named("Identity-V");
        assert_eq!((named.next(&[1, 2, 3], 0), named.next(&[1, 2, 3], 2), named.cid(0x102), named.vertical), ((0x102, 2), (3, 1), 0x102, true));
    }
}
