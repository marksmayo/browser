//! Which characters are emoji, and which of them belong together: a flag, a keycap, a skin tone or
//! a family is several characters that show as one picture (Unicode Technical Standard 51).

/// Characters that show as emoji without being asked to: Unicode's Emoji_Presentation.
#[rustfmt::skip]
const PICTURES: &[(u32, u32)] = &[
    (0x231A, 0x231B), (0x23E9, 0x23EC), (0x23F0, 0x23F0), (0x23F3, 0x23F3), (0x25FD, 0x25FE), (0x2614, 0x2615), (0x2648, 0x2653), (0x267F, 0x267F), (0x2693, 0x2693),
    (0x26A1, 0x26A1), (0x26AA, 0x26AB), (0x26BD, 0x26BE), (0x26C4, 0x26C5), (0x26CE, 0x26CE), (0x26D4, 0x26D4), (0x26EA, 0x26EA), (0x26F2, 0x26F3), (0x26F5, 0x26F5),
    (0x26FA, 0x26FA), (0x26FD, 0x26FD), (0x2705, 0x2705), (0x270A, 0x270B), (0x2728, 0x2728), (0x274C, 0x274C), (0x274E, 0x274E), (0x2753, 0x2755), (0x2757, 0x2757),
    (0x2795, 0x2797), (0x27B0, 0x27B0), (0x27BF, 0x27BF), (0x2B1B, 0x2B1C), (0x2B50, 0x2B50), (0x2B55, 0x2B55), (0x1F004, 0x1F004), (0x1F0CF, 0x1F0CF), (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A), (0x1F1E6, 0x1F1FF), (0x1F201, 0x1F201), (0x1F21A, 0x1F21A), (0x1F22F, 0x1F22F), (0x1F232, 0x1F236), (0x1F238, 0x1F23A), (0x1F250, 0x1F251),
    (0x1F300, 0x1F320), (0x1F32D, 0x1F335), (0x1F337, 0x1F37C), (0x1F37E, 0x1F393), (0x1F3A0, 0x1F3CA), (0x1F3CF, 0x1F3D3), (0x1F3E0, 0x1F3F0), (0x1F3F4, 0x1F3F4),
    (0x1F3F8, 0x1F43E), (0x1F440, 0x1F440), (0x1F442, 0x1F4FC), (0x1F4FF, 0x1F53D), (0x1F54B, 0x1F54E), (0x1F550, 0x1F567), (0x1F57A, 0x1F57A), (0x1F595, 0x1F596),
    (0x1F5A4, 0x1F5A4), (0x1F5FB, 0x1F64F), (0x1F680, 0x1F6C5), (0x1F6CC, 0x1F6CC), (0x1F6D0, 0x1F6D2), (0x1F6D5, 0x1F6D9), (0x1F6DC, 0x1F6DF), (0x1F6EB, 0x1F6EC),
    (0x1F6F4, 0x1F6FC), (0x1F7E0, 0x1F7EB), (0x1F7F0, 0x1F7F0), (0x1F90C, 0x1F93A), (0x1F93C, 0x1F945), (0x1F947, 0x1F9FF), (0x1FA70, 0x1FA7C), (0x1FA80, 0x1FADD),
    (0x1FADF, 0x1FAEB), (0x1FAEF, 0x1FAFA),
];

/// Characters below U+1F000 that can be shown as emoji, when what follows asks for it.
#[rustfmt::skip]
const SIGNS: &[(u32, u32)] = &[
    (0xA9, 0xA9), (0xAE, 0xAE), (0x203C, 0x203C), (0x2049, 0x2049), (0x2122, 0x2122), (0x2139, 0x2139), (0x2194, 0x2199), (0x21A9, 0x21AA), (0x231A, 0x231B), (0x2328, 0x2328),
    (0x23CF, 0x23CF), (0x23E9, 0x23F3), (0x23F8, 0x23FA), (0x24C2, 0x24C2), (0x25AA, 0x25AB), (0x25B6, 0x25B6), (0x25C0, 0x25C0), (0x25FB, 0x25FE), (0x2600, 0x27BF),
    (0x2934, 0x2935), (0x2B05, 0x2B07), (0x2B1B, 0x2B1C), (0x2B50, 0x2B50), (0x2B55, 0x2B55), (0x3030, 0x3030), (0x303D, 0x303D), (0x3297, 0x3297), (0x3299, 0x3299),
];

pub const AS_TEXT: char = '\u{FE0E}';
pub const AS_PICTURE: char = '\u{FE0F}';
const JOINER: char = '\u{200D}';
const KEYCAP: char = '\u{20E3}';

fn among(list: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    let i = list.partition_point(|r| r.1 < c);
    list.get(i).is_some_and(|r| r.0 <= c)
}

/// Does a character show as an emoji when nothing says how it should?
pub fn picture(c: char) -> bool {
    c as u32 >= 0x231A && among(PICTURES, c)
}

/// Can a character show as an emoji, if it is asked to?
pub fn able(c: char) -> bool {
    c as u32 >= 0x1F000 && (c as u32) < 0x1FB00 || among(SIGNS, c)
}

fn flag(c: char) -> bool {
    matches!(c, '\u{1F1E6}'..='\u{1F1FF}')
}

fn tone(c: char) -> bool {
    matches!(c, '\u{1F3FB}'..='\u{1F3FF}')
}

/// Does a character change how the one before it shows, or join with it?
pub fn joins(c: char) -> bool {
    matches!(c, JOINER | AS_TEXT | AS_PICTURE | KEYCAP | '\u{E0020}'..='\u{E007F}') || flag(c) || tone(c)
}

/// How many of the characters at the start of a text are one emoji; 0 if it does not begin with one.
/// A sign followed by the mark that asks for it as text is two characters, and no picture.
pub fn sequence(text: impl Iterator<Item = char> + Clone) -> usize {
    let mut rest = text.peekable();
    let Some(first) = rest.next() else { return 0 };
    if flag(first) {
        return if rest.next().is_some_and(flag) { 2 } else { 1 };
    }
    if matches!(first, '0'..='9' | '#' | '*') {
        let styled = rest.next_if_eq(&AS_PICTURE).is_some();
        return if rest.next() == Some(KEYCAP) { 2 + styled as usize } else { 0 };
    }
    if !able(first) {
        return 0;
    }
    let mut n = 1;
    loop {
        // How it is to look: a colour of skin, or the mark that asks for text or for a picture.
        while rest.next_if(|&c| c == AS_PICTURE || c == AS_TEXT || tone(c)).is_some() {
            n += 1;
        }
        // The flags of parts of a country are spelled out in characters of their own.
        while rest.next_if(|c| matches!(c, '\u{E0020}'..='\u{E007F}')).is_some() {
            n += 1;
        }
        let mut ahead = rest.clone();
        if ahead.next() != Some(JOINER) || !ahead.next().is_some_and(able) {
            return n;
        }
        rest = ahead;
        n += 2;
    }
}

/// The place after the character at `at` of a text, or after the whole of the emoji it begins.
pub fn after(text: &[char], at: usize) -> usize {
    (at + sequence(text.get(at..).unwrap_or_default().iter().copied()).max(1)).min(text.len())
}

/// For each character of a text, whether it is not one of the later ones of an emoji.
pub fn firsts(text: &str) -> Vec<bool> {
    if text.is_ascii() {
        return vec![true; text.len()];
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = vec![false; chars.len()];
    let mut at = 0;
    while at < chars.len() {
        out[at] = true;
        at = after(&chars, at);
    }
    out
}

/// The place before the character that ends at `at`, or before the whole of the emoji that does.
pub fn before(text: &[char], at: usize) -> usize {
    let at = at.min(text.len());
    if at < 2 || text[at - 1].is_ascii() {
        return at.saturating_sub(1);
    }
    // Emoji are read from their start, which is not far: from the last character that is none of theirs.
    let part = |c: char| joins(c) || able(c) || matches!(c, '0'..='9' | '#' | '*');
    let mut i = text[..at].iter().rposition(|&c| !part(c)).map_or(0, |i| i + 1).max(at.saturating_sub(256));
    while i < at {
        let next = after(text, i);
        if next >= at {
            return i;
        }
        i = next;
    }
    at - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(text: &str) -> Vec<usize> {
        let chars: Vec<char> = text.chars().collect();
        let (mut at, mut out) = (0, Vec::new());
        while at < chars.len() {
            let next = after(&chars, at);
            out.push(next - at);
            at = next;
        }
        // Backwards the same places are found.
        let (mut end, mut back) = (chars.len(), Vec::new());
        while end > 0 {
            let start = before(&chars, end);
            back.insert(0, end - start);
            end = start;
        }
        assert_eq!(out, back, "{text}");
        out
    }

    #[test]
    fn some_characters_are_pictures_by_themselves_and_some_only_when_asked() {
        for c in ['\u{1F600}', '\u{231A}', '\u{2B50}', '\u{1F1E6}', '\u{1FAE0}'] {
            assert!(picture(c) && able(c), "{c}");
        }
        for c in ['\u{2764}', '\u{A9}', '\u{2600}', '\u{1F5A5}', '\u{25B6}'] {
            assert!(!picture(c) && able(c), "{c}");
        }
        for c in ['a', '1', '#', '\u{E9}', '\u{4E00}', '\u{2014}', '\u{1D400}', '\u{20000}'] {
            assert!(!picture(c) && !able(c), "{c}");
        }
        for list in [PICTURES, SIGNS] {
            assert!(list.iter().all(|r| r.0 <= r.1) && list.windows(2).all(|w| w[0].1 < w[1].0), "in order, for the search");
        }
    }

    #[test]
    fn characters_that_make_one_picture_stay_together() {
        assert_eq!(parts("ab\u{1F600}c"), [1, 1, 1, 1]);
        assert_eq!(parts("\u{2764}\u{FE0F}\u{2764}\u{FE0E}\u{2764}"), [2, 2, 1]);
        assert_eq!(parts("\u{1F44D}\u{1F3FD}\u{1F44D}"), [2, 1], "a colour of skin");
        assert_eq!(parts("\u{1F1E6}\u{1F1FA}\u{1F1F3}\u{1F1FF}\u{1F1E6}"), [2, 2, 1], "flags are pairs of letters");
        assert_eq!(parts("1\u{FE0F}\u{20E3}#\u{20E3}12"), [3, 2, 1, 1], "keycaps");
        assert_eq!(parts("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}x"), [7, 1], "a family");
        assert_eq!(parts("\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}"), [4]);
        assert_eq!(parts("\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}!"), [7, 1], "Scotland");
        // What only looks like the start of something longer is left as it is.
        assert_eq!(parts("\u{1F468}\u{200D}a"), [1, 1, 1]);
        assert_eq!(parts("5\u{FE0F}5"), [1, 1, 1]);
        assert_eq!((after(&[], 0), before(&[], 0)), (0, 0));
    }
}
