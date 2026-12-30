//! The normal forms of Unicode: letters with accents as one character or as several.

use crate::atoms::QuickMap;
use std::sync::OnceLock;

struct Tables {
    /// What a character comes apart into, and whether only for the forms with a K.
    parts: QuickMap<u32, (Vec<u32>, bool)>,
    pairs: QuickMap<(u32, u32), u32>,
    classes: Vec<(u32, u32, u8)>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Tables { parts: QuickMap::default(), pairs: QuickMap::default(), classes: Vec::new() };
        let hex = |s: &str| u32::from_str_radix(s, 16).unwrap_or(0);
        let mut section = 0;
        for l in include_str!("normal.txt").lines() {
            if l == "#" {
                section += 1;
                continue;
            }
            let mut w = l.split(' ');
            let c = w.next().unwrap_or("");
            if section == 2 {
                let to = hex(w.next().unwrap_or(""));
                t.classes.push((hex(c), to, w.next().and_then(|n| n.parse().ok()).unwrap_or(0)));
                continue;
            }
            let parts: Vec<u32> = w.map(hex).collect();
            let n = hex(c.trim_end_matches('!'));
            if section == 0 && parts.len() == 2 && !c.ends_with('!') {
                t.pairs.insert((parts[0], parts[1]), n);
            }
            t.parts.insert(n, (parts, section == 1));
        }
        t
    })
}

fn class(t: &Tables, c: u32) -> u8 {
    let i = t.classes.partition_point(|r| r.1 < c);
    t.classes.get(i).filter(|r| r.0 <= c).map_or(0, |r| r.2)
}

fn apart(t: &Tables, c: u32, compat: bool, out: &mut Vec<u32>) {
    if (0xac00..0xd7a4).contains(&c) {
        let s = c - 0xac00;
        out.extend([0x1100 + s / 588, 0x1161 + s % 588 / 28]);
        if s % 28 > 0 {
            out.push(0x11a7 + s % 28);
        }
        return;
    }
    match t.parts.get(&c) {
        Some((p, k)) if compat || !k => p.iter().for_each(|&x| apart(t, x, compat, out)),
        _ => out.push(c),
    }
}

/// Bring text into a normal form: put together again or not, and with compatible characters alike.
pub fn normalize(units: &[u16], compose: bool, compat: bool) -> Vec<u16> {
    let t = tables();
    let mut v = Vec::new();
    for c in char::decode_utf16(units.iter().copied()) {
        apart(t, c.map_or_else(|e| e.unpaired_surrogate() as u32, |c| c as u32), compat, &mut v);
    }
    // Marks in the order of their classes.
    let classes: Vec<u8> = v.iter().map(|&c| class(t, c)).collect();
    let mut i = 0;
    while i < v.len() {
        let from = i;
        while i < v.len() && classes[i] != 0 {
            i += 1;
        }
        if i > from + 1 {
            let mut run: Vec<(u8, u32)> = (from..i).map(|k| (classes[k], v[k])).collect();
            run.sort_by_key(|x| x.0);
            run.iter().enumerate().for_each(|(k, x)| v[from + k] = x.1);
        }
        i = i.max(from + 1);
    }
    if compose {
        let mut out: Vec<u32> = Vec::with_capacity(v.len());
        let (mut start, mut last): (Option<usize>, u8) = (None, 0);
        for &c in &v {
            let k = class(t, c);
            if let Some(s) = start {
                let a = out[s];
                let next = out.len() == s + 1;
                if next || (last < k && last != 0) {
                    let one = if (0x1100..0x1113).contains(&a) && (0x1161..0x1176).contains(&c) {
                        Some(0xac00 + ((a - 0x1100) * 21 + c - 0x1161) * 28)
                    } else if (0xac00..0xd7a4).contains(&a) && (a - 0xac00) % 28 == 0 && (0x11a8..0x11c3).contains(&c) {
                        Some(a + c - 0x11a7)
                    } else {
                        t.pairs.get(&(a, c)).copied()
                    };
                    if let Some(x) = one {
                        out[s] = x;
                        continue;
                    }
                }
            }
            if k == 0 {
                start = Some(out.len());
            }
            last = k;
            out.push(c);
        }
        v = out;
    }
    let mut out = Vec::with_capacity(v.len());
    v.into_iter().for_each(|c| crate::lexer::push_cp(&mut out, c));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        let n = |s: &str, c, k| String::from_utf16(&normalize(&s.encode_utf16().collect::<Vec<_>>(), c, k)).unwrap();
        assert_eq!(n("\u{1e9b}\u{323}", true, false), "\u{1e9b}\u{323}");
        assert_eq!(n("\u{1e9b}\u{323}", false, false), "\u{17f}\u{323}\u{307}");
        assert_eq!(n("\u{1e9b}\u{323}", true, true), "\u{1e69}");
        assert_eq!(n("\u{1e9b}\u{323}", false, true), "s\u{323}\u{307}");
        assert_eq!(n("\u{d55c}", false, false), "\u{1112}\u{1161}\u{11ab}");
        assert_eq!(n("\u{1112}\u{1161}\u{11ab}", true, false), "\u{d55c}");
        assert_eq!(n("e\u{301}x", true, false), "\u{e9}x");
    }
}
