//! Which of the shapes a font has for its characters are wanted: `font-feature-settings`, the
//! `font-variant-*` properties and `font-kerning` (CSS Fonts 4, 6). And which font of a family, apart
//! from its weight: how wide and how slanted, at which place of its axes, how large its letters are to
//! be and in which colours.

use crate::css::Tok;
use std::rc::Rc;

/// The properties that take a few words each: the name, the word for none of them, and the words,
/// each with a letter for the kind it is of. Of one kind there can be only one.
#[rustfmt::skip]
pub const SETS: [(&str, &str, &[(&str, u8)]); 12] = [
    ("font-variant-ligatures", "normal", &[("none", b'*'), ("common-ligatures", b'a'), ("no-common-ligatures", b'a'), ("discretionary-ligatures", b'b'), ("no-discretionary-ligatures", b'b'),
        ("historical-ligatures", b'c'), ("no-historical-ligatures", b'c'), ("contextual", b'd'), ("no-contextual", b'd')]),
    ("font-variant-caps", "normal", &[("small-caps", b'*'), ("all-small-caps", b'*'), ("petite-caps", b'*'), ("all-petite-caps", b'*'), ("unicase", b'*'), ("titling-caps", b'*')]),
    ("font-variant-numeric", "normal", &[("lining-nums", b'a'), ("oldstyle-nums", b'a'), ("proportional-nums", b'b'), ("tabular-nums", b'b'), ("diagonal-fractions", b'c'), ("stacked-fractions", b'c'),
        ("ordinal", b'd'), ("slashed-zero", b'e')]),
    ("font-variant-east-asian", "normal", &[("jis78", b'a'), ("jis83", b'a'), ("jis90", b'a'), ("jis04", b'a'), ("simplified", b'a'), ("traditional", b'a'), ("full-width", b'b'), ("proportional-width", b'b'),
        ("ruby", b'c')]),
    ("font-variant-position", "normal", &[("sub", b'*'), ("super", b'*')]),
    ("font-variant-emoji", "normal", &[("text", b'*'), ("emoji", b'*'), ("unicode", b'*')]),
    ("font-variant-alternates", "normal", &[("historical-forms", b'a')]),
    ("font-kerning", "auto", &[("normal", b'*'), ("none", b'*')]),
    ("font-synthesis-weight", "auto", &[("none", b'*')]),
    ("font-synthesis-style", "auto", &[("none", b'*')]),
    ("font-synthesis-small-caps", "auto", &[("none", b'*')]),
    ("font-optical-sizing", "auto", &[("none", b'*')]),
];
const LIGATURES: usize = 0;
const CAPS: usize = 1;
const NUMERIC: usize = 2;
const EAST_ASIAN: usize = 3;
const POSITION: usize = 4;
const EMOJI: usize = 5;
const ALTERNATES: usize = 6;
const KERNING: usize = 7;
const MADE_BOLD: usize = 8;
const MADE_SLANTED: usize = 9;
const MADE_SMALL: usize = 10;
const OPTICAL: usize = 11;

/// The features of each word of the four properties that stand for them one by one.
const NUMERIC_TAGS: [&[u8; 4]; 8] = [b"lnum", b"onum", b"pnum", b"tnum", b"frac", b"afrc", b"ordn", b"zero"];
const EAST_ASIAN_TAGS: [&[u8; 4]; 9] = [b"jp78", b"jp83", b"jp90", b"jp04", b"smpl", b"trad", b"fwid", b"pwid", b"ruby"];

/// A feature, by its four letters, and the number it is given: 0 turns it off.
pub type Feature = ([u8; 4], u32);

/// A place on an axis of a variable font: its four letters, and the bits of the number, so that it can be compared.
pub type Place = ([u8; 4], u32);

/// The sorts of shapes that a font numbers and `@font-feature-values` names, in the order they are
/// told of an element, how many of them can be asked for at once, and how many numbers a name can have.
const NAMED: [(&str, usize, usize); 6] = [("stylistic", 1, 1), ("swash", 1, 1), ("ornaments", 1, 1), ("annotation", 1, 1), ("styleset", 99, 99), ("character-variant", 99, 2)];

/// Names for shapes: which of `NAMED` they are of, and the names.
pub type Names = Rc<[(u8, Rc<[Rc<str>]>)]>;

/// What of a font `font-size-adjust` goes by.
pub const MEASURES: [&str; 5] = ["ex-height", "cap-height", "ch-width", "ic-width", "ic-height"];

/// `font-palette`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Palette {
    #[default]
    Normal,
    Light,
    Dark,
    /// One of the page's `@font-palette-values`.
    Named(Rc<str>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Look {
    /// For each of `SETS`, a bit for each word that is there.
    pub sets: [u16; 12],
    pub settings: Rc<[Feature]>,
    /// What is asked for by name in `font-variant-alternates`.
    pub names: Names,
    /// How far `font-style: oblique` leans if it says so, in hundredths of a degree.
    pub lean: Option<i32>,
    /// `font-stretch`: how much wider than usual, in hundredths of a percent.
    pub wider: i32,
    pub places: Rc<[Place]>,
    /// `font-size-adjust`: which of `MEASURES`, and the bits of the number it is to be; that of the first font if there is none.
    pub adjust: Option<(u8, Option<u32>)>,
    pub palette: Palette,
}

/// One of the parts of `Look` that are not words, as a declaration sets it.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// `font-style`: is it slanted, and how far if that is said?
    Lean(bool, Option<i32>),
    Wider(i32),
    Places(Rc<[Place]>),
    Adjust(Option<(u8, Option<u32>)>),
    Palette(Palette),
    /// `font-variant-alternates`, with its bits of `SETS`.
    Names(u16, Names),
}

/// The words of `font-stretch`, and what they come to in hundredths of a percent.
const WIDTHS: [(&str, i32); 9] = [("normal", 10000), ("ultra-condensed", 5000), ("extra-condensed", 6250), ("condensed", 7500), ("semi-condensed", 8750), ("semi-expanded", 11250), ("expanded", 12500), ("extra-expanded", 15000), ("ultra-expanded", 20000)];

/// A width of `font-stretch`, in hundredths of a percent. `font` takes only the words.
pub fn width(t: &Tok, words: bool) -> Option<i32> {
    match t {
        Tok::Ident(w) => WIDTHS.iter().find(|n| w.eq_ignore_ascii_case(n.0)).map(|n| n.1),
        Tok::Pct(p) if *p >= 0.0 && !words => Some((p * 100.0).round() as i32),
        _ => None,
    }
}

pub fn width_word(w: i32) -> Option<&'static str> {
    WIDTHS.iter().find(|n| n.1 == w).map(|n| n.0)
}

/// An angle that `oblique` can lean, in hundredths of a degree.
pub fn angle(t: &Tok) -> Option<i32> {
    let Tok::Dim(n, u) = t else { return None };
    let d = match u.to_ascii_lowercase().as_str() {
        "deg" => *n,
        "rad" => n.to_degrees(),
        "turn" => n * 360.0,
        "grad" => n * 0.9,
        _ => return None,
    };
    (-90.0..=90.0).contains(&d).then(|| (d * 100.0).round() as i32)
}

/// `font-style`: how much of `v` it takes, and what it comes to.
pub fn style(v: &[&Tok]) -> Option<(usize, Part)> {
    let Some(Tok::Ident(w)) = v.first() else { return None };
    match w.to_ascii_lowercase().as_str() {
        "normal" => Some((1, Part::Lean(false, None))),
        "italic" => Some((1, Part::Lean(true, None))),
        "oblique" => Some(match v.get(1).and_then(|t| angle(t)) {
            // Not leaning is not being slanted.
            Some(0) => (2, Part::Lean(false, None)),
            Some(a) => (2, Part::Lean(a >= 1400, Some(a))),
            None => (1, Part::Lean(true, Some(OBLIQUE))),
        }),
        _ => None,
    }
}
/// What `oblique` leans when it does not say.
const OBLIQUE: i32 = i32::MAX;

/// `font-variation-settings`: "wght" 350, "wdth" 80.
pub fn places(raw: &[Tok]) -> Option<Rc<[Place]>> {
    if let [Tok::Ident(w)] = &raw.iter().filter(|t| !matches!(t, Tok::Ws)).cloned().collect::<Vec<_>>()[..] {
        return w.eq_ignore_ascii_case("normal").then(|| Rc::from([]));
    }
    let mut out: Vec<Place> = Vec::new();
    for part in raw.split(|t| matches!(t, Tok::Comma)) {
        let v: Vec<&Tok> = part.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        let [Tok::Str(tag), n] = v[..] else { return None };
        let n = crate::cssx::plain_number(n)?;
        let tag: [u8; 4] = tag.as_bytes().try_into().ok().filter(|t: &[u8; 4]| t.iter().all(|b| (0x20..0x7F).contains(b)))?;
        out.retain(|p| p.0 != tag);
        out.push((tag, (n + 0.0).to_bits()));
    }
    out.sort_unstable();
    Some(out.into())
}

pub fn places_written(list: &[Place]) -> String {
    if list.is_empty() {
        return "normal".to_string();
    }
    list.iter().map(|p| format!("\"{}\" {}", tag_written(p.0), f32::from_bits(p.1))).collect::<Vec<_>>().join(", ")
}

fn tag_written(tag: [u8; 4]) -> String {
    let tag: String = tag.iter().map(|&b| b as char).collect();
    tag.replace('\\', "\\\\").replace('"', "\\\"")
}

/// `font-size-adjust`.
pub fn adjust(v: &[&Tok]) -> Option<Option<(u8, Option<u32>)>> {
    let (measure, n) = match v {
        [Tok::Ident(w)] if w.eq_ignore_ascii_case("none") => return Some(None),
        [n] => (0, n),
        [Tok::Ident(w), n] => (MEASURES.iter().position(|m| w.eq_ignore_ascii_case(m))?, n),
        _ => return None,
    };
    let to = match n {
        Tok::Ident(w) if w.eq_ignore_ascii_case("from-font") => None,
        n => Some(crate::cssx::plain_number(n).filter(|n| *n >= 0.0)?.to_bits()),
    };
    Some(Some((measure as u8, to)))
}

pub fn adjust_written(a: Option<(u8, Option<u32>)>) -> String {
    let Some((m, n)) = a else { return "none".to_string() };
    let n = n.map_or("from-font".to_string(), |n| f32::from_bits(n).to_string());
    if m == 0 { n } else { format!("{} {n}", MEASURES[m as usize]) }
}

/// `font-palette`.
pub fn palette(v: &[&Tok]) -> Option<Palette> {
    let [Tok::Ident(w)] = v else { return None };
    Some(match w.to_ascii_lowercase().as_str() {
        "normal" => Palette::Normal,
        "light" => Palette::Light,
        "dark" => Palette::Dark,
        _ if w.starts_with("--") => Palette::Named(w.as_str().into()),
        _ => return None,
    })
}

impl Palette {
    pub fn written(&self) -> String {
        match self {
            Palette::Normal => "normal",
            Palette::Light => "light",
            Palette::Dark => "dark",
            Palette::Named(n) => n,
        }
        .to_string()
    }
}

/// `font-variant-alternates`: words of `SETS`, and names in brackets.
pub fn alternates(v: &[&Tok]) -> Option<Part> {
    let (mut bits, mut names) = (0, Vec::new());
    if let [Tok::Ident(w)] = v {
        if w.eq_ignore_ascii_case("normal") {
            return Some(Part::Names(0, Rc::from([])));
        }
    }
    for t in v {
        match t {
            Tok::Ident(w) => add(SETS[ALTERNATES].2, &mut bits, w)?,
            t => named(t, &mut names)?,
        }
    }
    names.sort_by_key(|n: &(u8, _)| n.0);
    (!v.is_empty()).then(|| Part::Names(bits, names.into()))
}

fn named(t: &Tok, names: &mut Vec<(u8, Rc<[Rc<str>]>)>) -> Option<()> {
    let Tok::Function(f, args) = t else { return None };
    let kind = NAMED.iter().position(|n| f.eq_ignore_ascii_case(n.0))?;
    let list: Option<Vec<Rc<str>>> = args.split(|t| matches!(t, Tok::Comma)).map(|part| match &part.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>()[..] {
        [Tok::Ident(n)] => Some(n.as_str().into()),
        _ => None,
    }).collect();
    let list = list.filter(|l| l.len() <= NAMED[kind].1 && !names.iter().any(|n| n.0 as usize == kind))?;
    names.push((kind as u8, list.into()));
    Some(())
}

pub fn alternates_written(bits: u16, names: &Names) -> String {
    let mut out: Vec<String> = names.iter().map(|(k, l)| format!("{}({})", NAMED[*k as usize].0, l.join(", "))).collect();
    if bits != 0 || names.is_empty() {
        // The words come after `stylistic()` and before the rest.
        out.insert(names.iter().take_while(|n| n.0 == 0).count(), written(ALTERNATES, bits));
    }
    out.join(" ")
}

/// `font-synthesis`: what may be made up, as the words of its three longhands.
pub fn synthesis(v: &[&Tok]) -> Option<[u16; 3]> {
    const WORDS: [&str; 3] = ["weight", "style", "small-caps"];
    let mut out = [1u16; 3];
    if let [Tok::Ident(w)] = v {
        if w.eq_ignore_ascii_case("none") {
            return Some(out);
        }
    }
    for t in v {
        let Tok::Ident(w) = t else { return None };
        let i = WORDS.iter().position(|n| w.eq_ignore_ascii_case(n)).filter(|&i| out[i] != 0)?;
        out[i] = 0;
    }
    (!v.is_empty()).then_some(out)
}

pub fn synthesis_written(look: &Look) -> String {
    let on: Vec<&str> = ["weight", "style", "small-caps"].into_iter().zip(&look.sets[MADE_BOLD..=MADE_SMALL]).filter(|(_, s)| **s == 0).map(|(w, _)| w).collect();
    if on.is_empty() { "none".to_string() } else { on.join(" ") }
}

/// An `@font-palette-values` rule: what it is called, the fonts it is for, the palette it starts from and
/// the colours that are other ones (0xAARRGGBB).
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteRule {
    pub name: Rc<str>,
    pub families: Vec<String>,
    pub base: Base,
    pub colours: Rc<[(u16, u32)]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Base {
    Nth(u16),
    Light,
    Dark,
}

pub fn palette_rule(prelude: &[Tok], body: &[Tok]) -> Option<PaletteRule> {
    let name = prelude.iter().find_map(|t| if let Tok::Ident(n) = t { Some(n.as_str()) } else { None }).filter(|n| n.starts_with("--"))?;
    let mut rule = PaletteRule { name: name.into(), families: Vec::new(), base: Base::Nth(0), colours: Rc::from([]) };
    for d in body.split(|t| matches!(t, Tok::Semi)) {
        let v: Vec<&Tok> = d.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        let [Tok::Ident(name), Tok::Colon, v @ ..] = &v[..] else { continue };
        match name.to_ascii_lowercase().as_str() {
            "font-family" => rule.families = v.split(|t| matches!(t, Tok::Comma)).map(crate::webfont::name_of).collect(),
            "base-palette" => match v {
                [Tok::Num(n, true)] if *n >= 0.0 => rule.base = Base::Nth(*n as u16),
                [Tok::Ident(w)] if w.eq_ignore_ascii_case("light") => rule.base = Base::Light,
                [Tok::Ident(w)] if w.eq_ignore_ascii_case("dark") => rule.base = Base::Dark,
                _ => {}
            },
            "override-colors" => {
                let list: Option<Vec<(u16, u32)>> = v.split(|t| matches!(t, Tok::Comma)).map(|part| {
                    let [Tok::Num(n, true), c] = part else { return None };
                    let c = crate::css::parse_color(c)??;
                    (*n >= 0.0).then_some((*n as u16, (c.a as u32) << 24 | (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32))
                }).collect();
                if let Some(l) = list {
                    rule.colours = l.into();
                }
            }
            _ => {}
        }
    }
    (!rule.families.is_empty()).then_some(rule)
}

/// A name of an `@font-feature-values` rule: the family, which of `NAMED` it is of, and its numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    family: String,
    kind: u8,
    name: Rc<str>,
    numbers: Vec<u32>,
}

pub fn feature_values(prelude: &[Tok], body: &[Tok]) -> Vec<Value> {
    let prelude: Vec<&Tok> = prelude.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
    let families: Vec<String> = prelude.split(|t| matches!(t, Tok::Comma)).map(crate::webfont::name_of).filter(|f| !f.is_empty()).collect();
    let mut out = Vec::new();
    let mut at = None;
    for t in body {
        match t {
            Tok::At(k) => at = NAMED.iter().position(|n| k.eq_ignore_ascii_case(n.0)),
            Tok::Curly(list) => {
                let Some(kind) = at.take() else { continue };
                for d in list.split(|t| matches!(t, Tok::Semi)) {
                    let v: Vec<&Tok> = d.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
                    let [Tok::Ident(name), Tok::Colon, v @ ..] = &v[..] else { continue };
                    let numbers: Option<Vec<u32>> = v.iter().map(|t| if let Tok::Num(n, true) = t { (*n >= 0.0).then_some(*n as u32) } else { None }).collect();
                    let Some(numbers) = numbers.filter(|n| (1..=NAMED[kind].2).contains(&n.len())) else { continue };
                    out.extend(families.iter().map(|f| Value { family: f.clone(), kind: kind as u8, name: name.as_str().into(), numbers: numbers.clone() }));
                }
            }
            _ => {}
        }
    }
    out
}

/// How lower case and capitals are to be made smaller, for a font that has no small capitals.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Small {
    pub lower: bool,
    pub upper: bool,
}

/// The words of one of `SETS`, as bits; `None` if they are not such words, or do not go together.
pub fn words(set: usize, v: &[&Tok]) -> Option<u16> {
    let (_, none, list) = SETS[set];
    if let [Tok::Ident(w)] = v {
        if w.eq_ignore_ascii_case(none) {
            return Some(0);
        }
    }
    let mut bits = 0u16;
    for t in v {
        let Tok::Ident(w) = t else { return None };
        add(list, &mut bits, w)?;
    }
    (bits != 0).then_some(bits)
}

fn add(list: &[(&str, u8)], bits: &mut u16, word: &str) -> Option<()> {
    let at = list.iter().position(|(w, _)| w.eq_ignore_ascii_case(word))?;
    let kind = list[at].1;
    let clash = list.iter().enumerate().any(|(i, l)| *bits & 1 << i != 0 && (l.1 == kind || l.1 == b'*' || kind == b'*'));
    (!clash).then(|| *bits |= 1 << at)
}

/// The words of one of `SETS`, written out.
pub fn written(set: usize, bits: u16) -> String {
    let (_, none, list) = SETS[set];
    if bits == 0 {
        return none.to_string();
    }
    list.iter().enumerate().filter(|(i, _)| bits & 1 << i != 0).map(|(_, l)| l.0).collect::<Vec<_>>().join(" ")
}

/// `font-variant`: the words of all the properties it stands for, in any order, and the names of
/// `font-variant-alternates`. In that of ligatures `none` is one.
pub fn variant(v: &[&Tok]) -> Option<([u16; 7], Names)> {
    let mut sets = [0u16; 7];
    let mut names = Vec::new();
    if let [Tok::Ident(w)] = v {
        if w.eq_ignore_ascii_case("normal") {
            return Some((sets, Rc::from([])));
        }
        if w.eq_ignore_ascii_case("none") {
            sets[LIGATURES] = 1;
            return Some((sets, Rc::from([])));
        }
    }
    for t in v {
        let Tok::Ident(w) = t else {
            named(t, &mut names)?;
            continue;
        };
        let i = (0..7).find(|&i| SETS[i].2.iter().any(|l| l.0.eq_ignore_ascii_case(w))).filter(|_| !w.eq_ignore_ascii_case("none"))?;
        add(SETS[i].2, &mut sets[i], w)?;
    }
    names.sort_by_key(|n: &(u8, _)| n.0);
    Some((sets, names.into()))
}

/// `font-variant` as it is told of an element: empty if no value of it says the same.
pub fn variant_written(look: &Look) -> String {
    let some: Vec<String> = (0..7).filter(|&i| look.sets[i] != 0 || (i == ALTERNATES && !look.names.is_empty())).map(|i| if i == ALTERNATES { alternates_written(look.sets[i], &look.names) } else { written(i, look.sets[i]) }).collect();
    if look.sets[LIGATURES] & 1 != 0 && some.len() > 1 {
        return String::new();
    }
    if some.is_empty() { "normal".to_string() } else { some.join(" ") }
}

/// `font-feature-settings`: "smcp", "ss01" on, "cv02" 3.
pub fn settings(raw: &[Tok]) -> Option<Rc<[Feature]>> {
    let mut out: Vec<Feature> = Vec::new();
    for part in raw.split(|t| matches!(t, Tok::Comma)) {
        let v: Vec<&Tok> = part.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
        let (tag, value) = match v[..] {
            [Tok::Ident(w)] if w.eq_ignore_ascii_case("normal") && out.is_empty() && !raw.iter().any(|t| matches!(t, Tok::Comma)) => return Some(Rc::from([])),
            [Tok::Str(tag)] => (tag, 1),
            [Tok::Str(tag), Tok::Num(n, true)] if *n >= 0.0 => (tag, *n as u32),
            [Tok::Str(tag), Tok::Ident(w)] if w.eq_ignore_ascii_case("on") => (tag, 1),
            [Tok::Str(tag), Tok::Ident(w)] if w.eq_ignore_ascii_case("off") => (tag, 0),
            _ => return None,
        };
        let tag: [u8; 4] = tag.as_bytes().try_into().ok().filter(|t: &[u8; 4]| t.iter().all(|b| (0x20..0x7F).contains(b)))?;
        // Of one that is named twice the last counts; they are told in the order of their names.
        out.retain(|f| f.0 != tag);
        out.push((tag, value));
    }
    out.sort_unstable();
    Some(out.into())
}

pub fn settings_written(list: &[Feature]) -> String {
    if list.is_empty() {
        return "normal".to_string();
    }
    let one = |f: &Feature| {
        let tag = tag_written(f.0);
        if f.1 == 1 { format!("\"{tag}\"") } else { format!("\"{tag}\" {}", f.1) }
    };
    list.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// How far italic letters lean, in degrees.
pub const ITALIC: f32 = 14.0;

impl Look {
    fn has(&self, set: usize, word: &str) -> bool {
        SETS[set].2.iter().position(|w| w.0 == word).is_some_and(|i| self.sets[set] & 1 << i != 0)
    }

    pub fn kerning(&self) -> bool {
        !self.has(KERNING, "none")
    }

    /// May a face be made heavier, slanted, or its capitals smaller, where a family has none that is?
    pub fn may_be_made(&self) -> (bool, bool, bool) {
        (self.sets[MADE_BOLD] == 0, self.sets[MADE_SLANTED] == 0, self.sets[MADE_SMALL] == 0)
    }

    /// Is a font to be fitted to the size of the text, if it can?
    pub fn optical(&self) -> bool {
        self.sets[OPTICAL] == 0
    }

    /// How far text leans that is `italic`, in degrees.
    pub fn slope(&self, italic: bool) -> f32 {
        match self.lean {
            Some(a) if a != OBLIQUE => a as f32 / 100.0,
            _ if italic => ITALIC,
            _ => 0.0,
        }
    }

    /// `font-style`, written out.
    pub fn style_written(&self, italic: bool) -> String {
        match self.lean {
            Some(OBLIQUE) if italic => "oblique".to_string(),
            Some(a) => format!("oblique {}deg", a as f32 / 100.0),
            None => if italic { "italic" } else { "normal" }.to_string(),
        }
    }

    /// How wide a face is wanted, in percent.
    pub fn width(&self) -> f32 {
        (self.wider + 10000) as f32 / 100.0
    }

    /// Set a part, or the slant of the style it is of.
    pub fn set(look: &mut Rc<Look>, italic: &mut bool, part: &Part) {
        macro_rules! put {
            ($($f:ident = $v:expr),*) => { $(if look.$f != $v { Rc::make_mut(look).$f = $v.clone(); })* };
        }
        match part {
            Part::Lean(on, by) => {
                *italic = *on;
                put!(lean = *by);
            }
            Part::Wider(w) => put!(wider = *w),
            Part::Places(p) => put!(places = *p),
            Part::Adjust(a) => put!(adjust = *a),
            Part::Palette(p) => put!(palette = *p),
            Part::Names(bits, n) => {
                put!(names = *n);
                if look.sets[ALTERNATES] != *bits {
                    Rc::make_mut(look).sets[ALTERNATES] = *bits;
                }
            }
        }
    }

    /// The features that the names of `font-variant-alternates` stand for in a family.
    pub fn named(&self, family: &str, values: &[Value]) -> Vec<Feature> {
        let mut out = Vec::new();
        for (kind, names) in self.names.iter() {
            for name in names.iter() {
                let Some(v) = values.iter().rev().find(|v| v.kind == *kind && v.name == *name && v.family.eq_ignore_ascii_case(family)) else { continue };
                let n = v.numbers[0];
                // `ss07` and `cv07` are numbered in their names.
                let nth = |a: &[u8; 2], n: u32| [a[0], a[1], b'0' + (n / 10) as u8, b'0' + (n % 10) as u8];
                match NAMED[*kind as usize].0 {
                    "stylistic" => out.push((*b"salt", n)),
                    "styleset" => out.extend(v.numbers.iter().filter(|n| (1..=20).contains(*n)).map(|&n| (nth(b"ss", n), 1))),
                    "character-variant" if (1..=99).contains(&n) => out.push((nth(b"cv", n), v.numbers.get(1).copied().unwrap_or(1))),
                    "swash" => out.extend([(*b"swsh", n), (*b"cswh", n)]),
                    "ornaments" => out.push((*b"ornm", n)),
                    "annotation" => out.push((*b"nalt", n)),
                    _ => {}
                }
            }
        }
        out
    }

    /// How characters that can be either show when nothing follows them: as text, or as a picture.
    pub fn emoji(&self) -> Option<bool> {
        if self.has(EMOJI, "text") {
            Some(false)
        } else if self.has(EMOJI, "emoji") {
            Some(true)
        } else {
            None
        }
    }

    /// Does each character that can be either show as it is by itself, whichever font comes first?
    pub fn by_kind(&self) -> bool {
        self.has(EMOJI, "unicode")
    }

    /// Is it said at all how such characters show?
    pub fn sorts(&self) -> bool {
        self.sets[EMOJI] != 0
    }

    /// The features to be on and off. `spaced`: the letters are set apart, so that none of them join
    /// that do not have to (CSS Text 3, 8.2). `own`: what the rule of the font says, which counts
    /// before what is usual, and after what the element says (CSS Fonts 4, 7.2).
    pub fn features(&self, spaced: bool, own: &[Feature]) -> Vec<Feature> {
        let mut out: Vec<Feature> = [b"ccmp", b"locl", b"rlig", b"rclt", b"dist"].map(|t| (*t, 1)).to_vec();
        out.extend(own);
        let none = spaced || self.has(LIGATURES, "none");
        let mut join = |tags: &[&[u8; 4]], usual: bool, on: &str, off: &str| {
            let said = none || self.has(LIGATURES, on) || self.has(LIGATURES, off);
            let on = !none && (usual || self.has(LIGATURES, on)) && !self.has(LIGATURES, off);
            out.extend(tags.iter().filter(|t| said || !own.iter().any(|f| f.0 == ***t)).map(|t| (**t, on as u32)));
        };
        join(&[b"liga", b"clig"], true, "common-ligatures", "no-common-ligatures");
        join(&[b"dlig"], false, "discretionary-ligatures", "no-discretionary-ligatures");
        join(&[b"hlig"], false, "historical-ligatures", "no-historical-ligatures");
        join(&[b"calt"], true, "contextual", "no-contextual");
        let caps: &[&[u8; 4]] = match self.sets[CAPS] {
            1 => &[b"smcp"],
            2 => &[b"smcp", b"c2sc"],
            4 => &[b"pcap"],
            8 => &[b"pcap", b"c2pc"],
            16 => &[b"unic"],
            32 => &[b"titl"],
            _ => &[],
        };
        out.extend(caps.iter().map(|t| (**t, 1)));
        for (set, tags) in [(NUMERIC, &NUMERIC_TAGS[..]), (EAST_ASIAN, &EAST_ASIAN_TAGS), (POSITION, &[b"subs", b"sups"]), (ALTERNATES, &[b"hist"])] {
            out.extend(tags.iter().enumerate().filter(|(i, _)| self.sets[set] & 1 << i != 0).map(|(_, t)| (**t, 1)));
        }
        out.extend(self.settings.iter().copied());
        out
    }

    /// The features small capitals need, and what is to be made smaller in a font that has not got them.
    pub fn small(&self) -> Option<(&'static [&'static [u8; 4]], Small)> {
        Some(match self.sets[CAPS] {
            1 => (&[b"smcp"], Small { lower: true, upper: false }),
            2 => (&[b"smcp", b"c2sc"], Small { lower: true, upper: true }),
            4 => (&[b"pcap"], Small { lower: true, upper: false }),
            8 => (&[b"pcap", b"c2pc"], Small { lower: true, upper: true }),
            16 => (&[b"unic"], Small { lower: false, upper: true }),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::tokenize;

    fn read(set: usize, text: &str) -> Option<String> {
        let toks = tokenize(text);
        words(set, &toks.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>()).map(|b| written(set, b))
    }

    #[test]
    fn words_of_a_kind_do_not_go_together() {
        assert_eq!(read(NUMERIC, "tabular-nums"), Some("tabular-nums".into()));
        assert_eq!(read(NUMERIC, "slashed-zero Oldstyle-Nums tabular-nums").as_deref(), Some("oldstyle-nums tabular-nums slashed-zero"), "in the order of the specification");
        assert_eq!(read(NUMERIC, "normal").as_deref(), Some("normal"));
        for bad in ["tabular-nums proportional-nums", "normal ordinal", "ordinal ordinal", "sub", "3", "ordinal, ordinal"] {
            assert_eq!(read(NUMERIC, bad), None, "{bad}");
        }
        assert_eq!(read(LIGATURES, "none").as_deref(), Some("none"));
        assert_eq!(read(LIGATURES, "none contextual"), None);
        assert_eq!(read(LIGATURES, "no-contextual common-ligatures").as_deref(), Some("common-ligatures no-contextual"));
        assert_eq!(read(CAPS, "small-caps unicase"), None);
        assert_eq!((read(KERNING, "auto").as_deref(), read(KERNING, "none").as_deref(), read(KERNING, "normal").as_deref(), read(KERNING, "0")), (Some("auto"), Some("none"), Some("normal"), None));
    }

    #[test]
    fn the_shorthand_takes_the_words_of_all() {
        let of = |text: &str| {
            let toks = tokenize(text);
            variant(&toks.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>()).map(|(s, names)| {
                let mut look = Look { names, ..Look::default() };
                look.sets[..7].copy_from_slice(&s);
                variant_written(&look)
            })
        };
        assert_eq!(of("ordinal small-caps no-contextual").as_deref(), Some("no-contextual small-caps ordinal"));
        assert_eq!((of("normal").as_deref(), of("none").as_deref()), (Some("normal"), Some("none")));
        assert_eq!((of("small-caps normal"), of("none small-caps"), of("small-caps small-caps"), of("sub super"), of("nonsense")), (None, None, None, None, None));
    }

    #[test]
    fn features_are_read_by_their_four_letters() {
        let of = |text: &str| settings(&tokenize(text)).map(|s| settings_written(&s));
        assert_eq!(of("normal").as_deref(), Some("normal"));
        assert_eq!(of("\"smcp\"").as_deref(), Some("\"smcp\""));
        assert_eq!(of("'tnum' on, \"cv02\" 3, 'liga' off").as_deref(), Some("\"cv02\" 3, \"liga\" 0, \"tnum\""));
        assert_eq!(of("'ss01' 1, 'ss01' 0").as_deref(), Some("\"ss01\" 0"), "the last counts");
        for bad in ["smcp", "'smc'", "'smcps'", "'smcp' -1", "'smcp' 1.5", "'smcp' on on", "'smcp',", "normal, 'smcp'", "'smcp', normal", "'sm\u{E9}p'"] {
            assert_eq!(of(bad), None, "{bad}");
        }
    }

    #[test]
    fn what_is_asked_for_by_letters_counts_before_what_is_asked_for_by_name() {
        let on = |look: &Look, spaced: bool, tag: &[u8; 4]| look.features(spaced, &[]).iter().rev().find(|f| &f.0 == tag).is_some_and(|f| f.1 > 0);
        let mut look = Look::default();
        assert!(on(&look, false, b"liga") && on(&look, false, b"calt") && !on(&look, false, b"dlig") && !on(&look, false, b"smcp"));
        assert!(!on(&look, true, b"liga") && on(&look, true, b"ccmp"), "letters that are set apart do not join");
        look.sets[LIGATURES] = 1;
        assert!(!on(&look, false, b"liga"));
        look.settings = Rc::from([(*b"liga", 1), (*b"tnum", 1)]);
        assert!(on(&look, false, b"liga") && on(&look, false, b"tnum"));
        look.sets[NUMERIC] = 1 << 3;
        look.settings = Rc::from([(*b"tnum", 0)]);
        assert!(!on(&look, false, b"tnum"));
    }

    #[test]
    fn the_rule_of_a_font_is_asked_before_the_element() {
        let on = |look: &Look, spaced: bool, tag: &[u8; 4], own: u32| look.features(spaced, &[(*tag, own)]).iter().rev().find(|f| &f.0 == tag).is_some_and(|f| f.1 > 0);
        let mut look = Look::default();
        assert!(!on(&look, false, b"liga", 0) && on(&look, false, b"dlig", 1) && on(&look, false, b"smcp", 1));
        assert!(!on(&look, true, b"dlig", 1), "letters that are set apart do not join");
        look.sets[LIGATURES] = 1 << 1 | 1 << 4;
        assert!(on(&look, false, b"liga", 0) && !on(&look, false, b"dlig", 1));
        look.settings = Rc::from([(*b"liga", 0)]);
        assert!(!on(&look, false, b"liga", 1));
    }
}
