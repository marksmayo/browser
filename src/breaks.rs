//! Where a line of text may end within what stands between two spaces (CSS Text 3, 5; UAX 14).
//!
//! Characters fall into classes, and a table says after which class a line may end before which other.
//! The table is what Chrome does, asked for every pair of the characters below. Two things are left out
//! that need a dictionary: the words of Thai and its neighbours, and hyphenation.

use crate::css::WordBreak;
use crate::emoji;

/// What may not begin a line, or only after some: a bit in the sets of `after`.
fn before(c: char) -> u32 {
    let class = match c {
        '!' | ')' | ',' | '.' | '/' | ':' | ';' | '?' | ']' | '}' => 0,
        '"' | '\'' => 1,
        '$' => 3,
        '%' => 4,
        '(' | '[' | '{' => 5,
        '+' | '\\' => 6,
        '-' | '|' => 7,
        '<' => 8,
        '\0'..='\u{7F}' => 2,
        '\u{AD}' | '\u{2010}' | '\u{2012}' | '\u{2013}' | '\u{2018}'..='\u{201F}' | '\u{2024}'..='\u{2026}' | '\u{2039}' | '\u{203A}' | '\u{AB}' | '\u{BB}' | '\u{2060}' | '\u{FEFF}' => 0,
        '\u{2014}' => 10,
        '\u{A0}' | '\u{2011}' | '\u{202F}' | '\u{2007}' => 11,
        '\u{200B}' | '\u{3000}' => 12,
        '\u{B0}' | '\u{A2}' | '\u{2030}'..='\u{2037}' | '\u{2103}' => 15,
        '\u{A3}'..='\u{A5}' | '\u{20A0}'..='\u{20CF}' | '\u{2116}' => 16,
        '\u{590}'..='\u{5FF}' => 17,
        c if closes(c) => 0,
        c if opens(c) => 14,
        c if wide(c) => 13,
        _ => 9,
    };
    1 << class
}

const fn set(classes: &[u32]) -> u32 {
    let (mut out, mut i) = (0, 0);
    while i < classes.len() {
        out |= 1 << classes[i];
        i += 1;
    }
    out
}
/// After letters and digits, and after the characters of writing where a line may end nearly anywhere.
const LETTER: u32 = set(&[10, 13, 14]);
const WIDE: u32 = set(&[2, 3, 5, 6, 8, 9, 10, 13, 14, 16, 17]);

/// The classes that may begin a line after this character.
fn after(c: char) -> u32 {
    match c {
        '!' | '}' => set(&[5, 8, 9, 10, 13, 14, 15, 16, 17]),
        '"' => set(&[5, 8]),
        '#' | '&' | '*' | '=' | '>' | '~' => set(&[5, 8, 10, 13, 14]),
        '$' => set(&[10, 14, 15, 16]),
        '%' | ')' | ',' | '.' | ':' | ';' | ']' => set(&[5, 8, 10, 13, 14, 15, 16]),
        '\'' | '(' | '[' | '{' => 0,
        '+' | '\\' => set(&[5, 8, 10, 14, 15, 16]),
        '-' => set(&[1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16, 17]),
        '/' => set(&[9, 10, 13, 14, 15, 16]),
        '?' => set(&[2, 3, 4, 5, 6, 7, 8, 9, 10, 13, 14, 15, 16, 17]),
        '|' => set(&[5, 8, 9, 10, 11, 13, 14, 15, 16, 17]),
        '\0'..='\u{7F}' => LETTER,
        '\u{2018}'..='\u{201F}' | '\u{2039}' | '\u{203A}' | '\u{AB}' | '\u{BB}' | '\u{2060}' | '\u{FEFF}' | '\u{A0}' | '\u{2011}' | '\u{202F}' | '\u{2007}' => 0,
        '\u{2014}' => set(&[2, 3, 4, 5, 6, 8, 9, 13, 14, 15, 16, 17]),
        '\u{AD}' | '\u{2010}' | '\u{2012}' | '\u{2013}' | '\u{3000}' | '\u{2000}'..='\u{200A}' => set(&[2, 3, 4, 5, 6, 8, 9, 10, 11, 13, 14, 15, 16, 17]),
        '\u{200B}' => !set(&[12]),
        '\u{B0}' | '\u{A2}' | '\u{2030}'..='\u{2037}' | '\u{2103}' => set(&[3, 4, 5, 6, 10, 13, 14, 15, 16]),
        '\u{A3}'..='\u{A5}' | '\u{20A0}'..='\u{20CF}' | '\u{2116}' => set(&[3, 4, 5, 6, 10, 14, 15, 16]),
        c if opens(c) => 0,
        c if closes(c) || matches!(c, '\u{2024}'..='\u{2026}') => set(&[2, 3, 4, 5, 6, 8, 9, 10, 13, 14, 15, 16, 17]),
        c if wide(c) => WIDE,
        _ => LETTER,
    }
}

/// East Asian brackets, and what stands at the end of a sentence or a word there.
fn opens(c: char) -> bool {
    matches!(c, '\u{3008}' | '\u{300A}' | '\u{300C}' | '\u{300E}' | '\u{3010}' | '\u{3014}' | '\u{3016}' | '\u{3018}' | '\u{301A}' | '\u{301D}' | '\u{FF08}' | '\u{FF3B}' | '\u{FF5B}' | '\u{FF5F}' | '\u{FF62}')
}
fn closes(c: char) -> bool {
    matches!(c, '\u{3001}' | '\u{3002}' | '\u{3005}' | '\u{3009}' | '\u{300B}' | '\u{300D}' | '\u{300F}' | '\u{3011}' | '\u{3015}' | '\u{3017}' | '\u{3019}' | '\u{301B}' | '\u{301C}' | '\u{301E}' | '\u{301F}'
        | '\u{303B}' | '\u{309B}'..='\u{309E}' | '\u{30A0}' | '\u{30FB}' | '\u{30FD}' | '\u{30FE}' | '\u{FF01}' | '\u{FF09}' | '\u{FF0C}' | '\u{FF0E}' | '\u{FF1A}' | '\u{FF1B}' | '\u{FF1F}' | '\u{FF3D}' | '\u{FF5D}'
        | '\u{FF60}' | '\u{FF61}' | '\u{FF63}'..='\u{FF65}')
}

/// Chinese, Japanese and Korean characters, and pictures.
fn wide(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x2E80..=0x2FFF | 0x3003..=0xA4CF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFDC | 0x1B000..=0x1B2FF | 0x1F000..=0x1FAFF | 0x20000..=0x3FFFF)
        || c > '\u{2300}' && emoji::picture(c)
}

/// Something that is part of the character before it.
fn continues(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F | 0x483..=0x489 | 0x591..=0x5BD | 0x610..=0x61A | 0x64B..=0x65F | 0x900..=0x903 | 0x93A..=0x93C | 0x93E..=0x94F | 0xE31 | 0xE34..=0xE3A | 0xE47..=0xE4E
        | 0x200C | 0x200D | 0x20D0..=0x20FF | 0x3099 | 0x309A | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0x1F3FB..=0x1F3FF | 0xE0100..=0xE01EF)
}

/// May a line end between these two characters? `older` is the one before them, if it belongs to the same word.
pub fn between(older: Option<char>, a: char, b: char, how: WordBreak) -> bool {
    if continues(b) || a == '\u{200D}' {
        return false;
    }
    let (mut from, mut to) = (after(a), before(b));
    if how == WordBreak::BreakAll && a.is_ascii() && b.is_ascii() {
        // Anywhere but before what closes and after what opens.
        return to & set(&[0, 1, 4]) == 0 && !matches!(a, '(' | '[' | '{' | '"' | '\'' | '$');
    }
    // A minus stays with its number.
    if a == '-' && b.is_ascii_digit() && !older.is_some_and(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let letter = |c: char| c.is_alphanumeric() || c == '_';
    match how {
        WordBreak::BreakAll => {
            // Letters are as free as those of Chinese.
            if letter(a) {
                from = WIDE;
            }
            if letter(b) {
                to = 1 << 13;
            }
        }
        WordBreak::KeepAll if letter(a) && letter(b) => return false,
        _ => {}
    }
    from & to != 0
}

/// How much of a word has to stay together at its start, in bytes: all of it, if a line cannot end in it.
pub fn first(word: &str, how: WordBreak) -> usize {
    if how != WordBreak::BreakAll && word.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return word.len();
    }
    let (mut older, mut last) = (None, None);
    let mut within = 0;
    for (i, c) in word.char_indices() {
        if within > 0 {
            within -= 1;
            continue;
        }
        if last.is_some_and(|a| between(older, a, c, how)) {
            return i;
        }
        if !continues(c) || c == '\u{200D}' {
            (older, last) = (last, Some(c));
        }
        if !c.is_ascii() {
            within = emoji::sequence(word[i..].chars()).saturating_sub(1);
        }
    }
    word.len()
}

/// The last two characters of a text that count, the last one first.
pub fn ending(text: &str) -> (Option<char>, Option<char>) {
    let mut own = text.chars().rev().filter(|&c| !continues(c) || c == '\u{200D}');
    (own.next(), own.next())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(mut word: &str, how: WordBreak) -> Vec<&str> {
        let mut out = Vec::new();
        while !word.is_empty() {
            let (a, b) = word.split_at(first(word, how));
            out.push(a);
            word = b;
        }
        out
    }

    #[test]
    fn lines_end_where_they_do_in_chrome() {
        // Asked of it, in lines of no width: `|` is where one ended.
        let normal = ["memory-|efficient", "-|foo", "-|-|foo", "a-|-|b", "-5", "2027-|01-|01", "a-|5", "(-|x)", "https://example.com/a/b-|c?|d=1&e", "and/or", "foo|—|bar", "3.14,15", "don't", "wait…|what", "a–|b", "漢|字|か|な。|漢|字", "「漢|字」|と", "漢|abc|字", "100%", "$5", "(a)|(b)", "😀|😀|a", "👩\u{200D}👩\u{200D}👧|👍\u{1F3FD}|🇦🇺|x", "e\u{301}e", "か\u{3099}|き", "한|국|어", "x\u{200B}|y", "a\u{AD}|b", "a\u{A0}b", "foo(bar", "a+b=c", "x.y(z)", "foo[0]", "C++/x", "é-|è", "ABC|漢"];
        let all = ["m|e|m|o|r|y|-|e|f|f|i|c|i|e|n|t", "-|f|o|o", "-|-|f|o|o", "a|-|-|b", "-|5", "2|0|2|7|-|0|1|-|0|1", "a|-|5", "(-|x)", "h|t|t|p|s://|e|x|a|m|p|l|e.|c|o|m/|a/|b|-|c?|d|=|1|&|e", "a|n|d/|o|r", "f|o|o|—|b|a|r", "3.|1|4,|1|5", "d|o|n't", "w|a|i|t…|w|h|a|t", "a–|b", "漢|字|か|な。|漢|字", "「漢|字」|と", "漢|a|b|c|字", "1|0|0%", "$5", "(a)|(b)", "😀|😀|a", "👩\u{200D}👩\u{200D}👧|👍\u{1F3FD}|🇦🇺|x", "e\u{301}|e", "か\u{3099}|き", "한|국|어", "x\u{200B}|y", "a\u{AD}|b", "a\u{A0}b", "f|o|o|(b|a|r", "a|+|b|=|c", "x.|y|(z)", "f|o|o|[0]", "C|+|+/|x", "A|B|C|漢"];
        let keep = ["memory-|efficient", "-|foo", "-|-|foo", "a-|-|b", "-5", "2027-|01-|01", "a-|5", "(-|x)", "https://example.com/a/b-|c?|d=1&e", "and/or", "foo|—|bar", "3.14,15", "don't", "wait…|what", "a–|b", "漢字かな。|漢字", "「漢字」|と", "漢abc字", "100%", "$5", "(a)|(b)", "😀|😀|a", "👩\u{200D}👩\u{200D}👧|👍\u{1F3FD}|🇦🇺|x", "e\u{301}e", "か\u{3099}き", "한국어", "x\u{200B}|y", "a\u{AD}|b", "a\u{A0}b", "foo(bar", "a+b=c", "x.y(z)", "foo[0]", "C++/x", "é-|è", "ABC漢"];
        for (how, said) in [(WordBreak::Normal, &normal[..]), (WordBreak::BreakAll, &all[..]), (WordBreak::KeepAll, &keep[..])] {
            for s in said {
                assert_eq!(split(&s.replace('|', ""), how).join("|"), *s, "{how:?}");
            }
        }
    }
}
