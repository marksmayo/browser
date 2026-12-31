//! Which of the shapes a font has for its characters are wanted: `font-feature-settings`, the
//! `font-variant-*` properties and `font-kerning` (CSS Fonts 4, 6).

use crate::css::Tok;
use std::rc::Rc;

/// The properties that take a few words each: the name, the word for none of them, and the words,
/// each with a letter for the kind it is of. Of one kind there can be only one.
#[rustfmt::skip]
pub const SETS: [(&str, &str, &[(&str, u8)]); 8] = [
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
];
const LIGATURES: usize = 0;
const CAPS: usize = 1;
const NUMERIC: usize = 2;
const EAST_ASIAN: usize = 3;
const POSITION: usize = 4;
const EMOJI: usize = 5;
const ALTERNATES: usize = 6;
const KERNING: usize = 7;

/// The features of each word of the four properties that stand for them one by one.
const NUMERIC_TAGS: [&[u8; 4]; 8] = [b"lnum", b"onum", b"pnum", b"tnum", b"frac", b"afrc", b"ordn", b"zero"];
const EAST_ASIAN_TAGS: [&[u8; 4]; 9] = [b"jp78", b"jp83", b"jp90", b"jp04", b"smpl", b"trad", b"fwid", b"pwid", b"ruby"];

/// A feature, by its four letters, and the number it is given: 0 turns it off.
pub type Feature = ([u8; 4], u32);

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Look {
    /// For each of `SETS`, a bit for each word that is there.
    pub sets: [u16; 8],
    pub settings: Rc<[Feature]>,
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

/// `font-variant`: the words of all the properties it stands for, in any order. In that of ligatures `none` is one.
pub fn variant(v: &[&Tok]) -> Option<[u16; 7]> {
    let mut sets = [0u16; 7];
    if let [Tok::Ident(w)] = v {
        if w.eq_ignore_ascii_case("normal") {
            return Some(sets);
        }
        if w.eq_ignore_ascii_case("none") {
            sets[LIGATURES] = 1;
            return Some(sets);
        }
    }
    for t in v {
        let Tok::Ident(w) = t else { return None };
        let i = (0..7).find(|&i| SETS[i].2.iter().any(|l| l.0.eq_ignore_ascii_case(w))).filter(|_| !w.eq_ignore_ascii_case("none"))?;
        add(SETS[i].2, &mut sets[i], w)?;
    }
    Some(sets)
}

/// `font-variant` as it is told of an element: empty if no value of it says the same.
pub fn variant_written(look: &Look) -> String {
    let some: Vec<String> = (0..7).filter(|&i| look.sets[i] != 0).map(|i| written(i, look.sets[i])).collect();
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
        let tag: String = f.0.iter().map(|&b| b as char).collect();
        let tag = tag.replace('\\', "\\\\").replace('"', "\\\"");
        if f.1 == 1 { format!("\"{tag}\"") } else { format!("\"{tag}\" {}", f.1) }
    };
    list.iter().map(one).collect::<Vec<_>>().join(", ")
}

impl Look {
    fn has(&self, set: usize, word: &str) -> bool {
        SETS[set].2.iter().position(|w| w.0 == word).is_some_and(|i| self.sets[set] & 1 << i != 0)
    }

    pub fn kerning(&self) -> bool {
        !self.has(KERNING, "none")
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
            variant(&toks.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>()).map(|s| {
                let mut look = Look::default();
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
