//! Numbers to text and back, the way JavaScript wants them.

use crate::lexer::{is_line, is_space};
use crate::value::Chars;

/// Digits in a radix to a number, rounded as they should be.
pub fn parse_radix(s: &str, radix: u32) -> f64 {
    let mut n = 0.0f64;
    let mut exact = true;
    for c in s.chars() {
        let d = c.to_digit(radix).unwrap_or(0) as f64;
        let next = n * radix as f64 + d;
        exact &= next <= 9007199254740992.0;
        n = next;
    }
    if exact || !radix.is_power_of_two() {
        if radix == 10 || !exact {
            return if radix == 10 { s.parse().unwrap_or(n) } else { n };
        }
        return n;
    }
    // Powers of two: round to even by hand, as adding digit by digit rounds more than once.
    let bits: Vec<u8> = s.chars().flat_map(|c| {
        let d = c.to_digit(radix).unwrap_or(0);
        (0..radix.trailing_zeros()).rev().map(move |i| (d >> i & 1) as u8)
    }).skip_while(|&b| b == 0).collect();
    if bits.len() > 1024 {
        return f64::INFINITY;
    }
    let mut m = 0u64;
    for &b in &bits[..53.min(bits.len())] {
        m = m << 1 | b as u64;
    }
    if bits.len() > 53 {
        let rest = &bits[53..];
        if rest[0] == 1 && (m & 1 == 1 || rest[1..].contains(&1)) {
            m += 1;
        }
        return m as f64 * 2f64.powi(rest.len() as i32);
    }
    m as f64
}

fn trim(c: Chars) -> (usize, usize) {
    let (mut a, mut b) = (0, c.len());
    while a < b && (is_space(c.at(a)) || is_line(c.at(a))) {
        a += 1;
    }
    while b > a && (is_space(c.at(b - 1)) || is_line(c.at(b - 1))) {
        b -= 1;
    }
    (a, b)
}
pub fn trimmed(c: Chars, start: bool, end: bool) -> (usize, usize) {
    let (a, b) = trim(c);
    if a == b && (start || end) {
        return if start { (c.len(), c.len()) } else { (0, 0) };
    }
    (if start { a } else { 0 }, if end { b } else { c.len() })
}

/// What `Number(string)` gives.
pub fn from_text(c: Chars) -> f64 {
    let (a, b) = trim(c);
    if a == b {
        return 0.0;
    }
    if b - a <= 9 && c.slice(a, b).iter().all(|d| (48..58).contains(&d)) {
        return c.slice(a, b).iter().fold(0u32, |n, d| n * 10 + d as u32 - 48) as f64;
    }
    let mut s = String::with_capacity(b - a);
    for u in c.slice(a, b).iter() {
        if u > 127 {
            return f64::NAN;
        }
        s.push(u as u8 as char);
    }
    if s.len() > 2 && s.as_bytes()[0] == b'0' {
        let radix = match s.as_bytes()[1] | 32 {
            b'x' => 16,
            b'o' => 8,
            b'b' => 2,
            _ => 0,
        };
        if radix > 0 {
            return if s[2..].chars().all(|c| c.is_digit(radix)) { parse_radix(&s[2..], radix) } else { f64::NAN };
        }
    }
    decimal(&s).filter(|x| x.1 == s.len()).map_or(f64::NAN, |x| x.0)
}

/// The longest decimal number that text starts with, and its length.
pub fn decimal(s: &str) -> Option<(f64, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    if s[i..].starts_with("Infinity") {
        return Some((if b[0] == b'-' { f64::NEG_INFINITY } else { f64::INFINITY }, i + 8));
    }
    let digits = |mut i: usize| {
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let whole = digits(i);
    let mut end = whole;
    let mut any = whole > i;
    if b.get(end) == Some(&b'.') {
        let f = digits(end + 1);
        any |= f > end + 1;
        end = if any { f } else { end };
    }
    if !any {
        return None;
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let mut e = end + 1;
        if matches!(b.get(e), Some(b'+' | b'-')) {
            e += 1;
        }
        let f = digits(e);
        if f > e {
            end = f;
        }
    }
    Some((s[..end].parse().unwrap_or(f64::NAN), end))
}

/// The shortest digits that read back as the same number, and where the point goes.
fn shortest(x: f64) -> (String, i32) {
    let s = format!("{x:e}");
    let (m, e) = s.split_once('e').unwrap();
    (m.replace('.', ""), e.parse::<i32>().unwrap() + 1)
}

pub fn to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if x.abs() < 1e15 && x.trunc() == x {
        return (x as i64).to_string();
    }
    let neg = if x < 0.0 { "-" } else { "" };
    let (d, n) = shortest(x.abs());
    let k = d.len() as i32;
    if k <= n && n <= 21 {
        format!("{neg}{d}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{neg}{}.{}", &d[..n as usize], &d[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("{neg}0.{}{d}", "0".repeat(-n as usize))
    } else {
        let e = n - 1;
        let sign = if e < 0 { '-' } else { '+' };
        if k == 1 { format!("{neg}{d}e{sign}{}", e.abs()) } else { format!("{neg}{}.{}e{sign}{}", &d[..1], &d[1..], e.abs()) }
    }
}

pub fn to_radix(x: f64, radix: u32) -> String {
    if radix == 10 || !x.is_finite() {
        return to_string(x);
    }
    let neg = x < 0.0;
    let x = x.abs();
    let mut whole = x.trunc();
    let mut part = x - whole;
    let digit = |d: u32| char::from_digit(d, radix).unwrap();
    let mut out = Vec::new();
    if whole >= 9007199254740992.0 {
        let n = crate::bigint::BigInt::from_f64(whole).to_radix(radix);
        return if neg { format!("-{n}") } else { n };
    }
    while whole >= 1.0 {
        out.push(digit((whole % radix as f64) as u32));
        whole = (whole / radix as f64).trunc();
    }
    if out.is_empty() {
        out.push('0');
    }
    if neg {
        out.push('-');
    }
    out.reverse();
    if part > 0.0 {
        out.push('.');
        // As many digits as it takes to tell the number from its neighbours.
        let mut delta = (0.5 * (f64::from_bits(x.to_bits() + 1) - x)).max(f64::from_bits(1));
        loop {
            part *= radix as f64;
            delta *= radix as f64;
            let mut d = part.trunc();
            part -= d;
            if part > 0.5 || (part == 0.5 && (d as u32) & 1 == 1) {
                if part + delta > 1.0 {
                    // Round up, carrying as far as it takes.
                    d += 1.0;
                    if d as u32 >= radix {
                        while let Some(c) = out.pop() {
                            if c == '.' {
                                break;
                            }
                            let v = c.to_digit(radix).unwrap() + 1;
                            if v < radix {
                                out.push(digit(v));
                                break;
                            }
                        }
                    } else {
                        out.push(digit(d as u32));
                    }
                    break;
                }
            }
            out.push(digit(d as u32));
            if part < delta {
                break;
            }
        }
    }
    out.into_iter().collect()
}

/// `n` digits of a positive number, halves rounded up, and where the point goes.
fn digits(x: f64, n: usize) -> (String, i32) {
    let s = format!("{:.*e}", n + 30, x);
    let (m, e) = s.split_once('e').unwrap();
    let mut e: i32 = e.parse().unwrap();
    let mut d: Vec<u8> = m.bytes().filter(|&c| c != b'.').collect();
    let up = d[n] >= b'5';
    d.truncate(n);
    if up {
        let mut i = n;
        loop {
            if i == 0 {
                d.insert(0, b'1');
                d.truncate(n.max(1));
                e += 1;
                break;
            }
            i -= 1;
            if d[i] == b'9' {
                d[i] = b'0';
            } else {
                d[i] += 1;
                break;
            }
        }
    }
    (String::from_utf8(d).unwrap(), e + 1)
}

pub fn to_fixed(x: f64, places: usize) -> String {
    if x.abs() >= 1e21 || x.is_nan() {
        return to_string(x);
    }
    let a = x.abs();
    let s = format!("{a:.places$}");
    // Rust rounds halves to even; here they go up.
    let more = format!("{a:.*}", places + 30);
    let cut = more.len() - 30;
    let tail = &more[cut..];
    let s = if tail.starts_with('5') && tail[1..].bytes().all(|c| c == b'0') {
        let head = &more[..cut];
        let mut d: Vec<u8> = head.trim_end_matches('.').bytes().collect();
        let mut i = d.len();
        loop {
            if i == 0 {
                d.insert(0, b'1');
                break;
            }
            i -= 1;
            match d[i] {
                b'.' => {}
                b'9' => d[i] = b'0',
                _ => {
                    d[i] += 1;
                    break;
                }
            }
        }
        String::from_utf8(d).unwrap()
    } else {
        s
    };
    if x < 0.0 { format!("-{s}") } else { s }
}

pub fn to_exponential(x: f64, places: Option<usize>) -> String {
    let neg = if x < 0.0 { "-" } else { "" };
    let a = x.abs();
    let (d, n) = if a == 0.0 {
        ("0".repeat(places.unwrap_or(0) + 1), 1)
    } else {
        match places {
            Some(p) => digits(a, p + 1),
            None => shortest(a),
        }
    };
    let e = n - 1;
    let dot = if d.len() > 1 { "." } else { "" };
    format!("{neg}{}{dot}{}e{}{}", &d[..1], &d[1..], if e < 0 { '-' } else { '+' }, e.abs())
}

pub fn to_precision(x: f64, p: usize) -> String {
    let neg = if x < 0.0 { "-" } else { "" };
    let a = x.abs();
    let (d, n) = if a == 0.0 { ("0".repeat(p), 1) } else { digits(a, p) };
    let e = n - 1;
    if e < -6 || e >= p as i32 {
        let dot = if p > 1 { "." } else { "" };
        return format!("{neg}{}{dot}{}e{}{}", &d[..1], &d[1..], if e < 0 { '-' } else { '+' }, e.abs());
    }
    if e == p as i32 - 1 {
        format!("{neg}{d}")
    } else if e >= 0 {
        format!("{neg}{}.{}", &d[..n as usize], &d[n as usize..])
    } else {
        format!("{neg}0.{}{d}", "0".repeat(-n as usize))
    }
}

/// To a 32-bit integer, wrapping round.
#[inline(always)]
pub fn to_int32(x: f64) -> i32 {
    if x.abs() < 9e18 {
        // SAFETY: the comparison holds for no NaN and no infinity, and what is left when the
        // fraction is cut off lies well within what 64 bits hold. The low half of that is the
        // answer, and the processor need not look out for numbers that do not fit.
        unsafe { x.to_int_unchecked::<i64>() as i32 }
    } else {
        wrap(x)
    }
}
#[cold]
fn wrap(x: f64) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    let m = x.trunc() % 4294967296.0;
    (if m < 0.0 { m + 4294967296.0 } else { m }) as u32 as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_to_text() {
        for (x, s) in [
            (0.1, "0.1"), (-0.0, "0"), (1e21, "1e+21"), (123456789012345680000.0, "123456789012345680000"), (1e-7, "1e-7"), (0.000001, "0.000001"),
            (1.5e300, "1.5e+300"), (-42.0, "-42"), (5e-324, "5e-324"), (1.7976931348623157e308, "1.7976931348623157e+308"), (100.0, "100"),
        ] {
            assert_eq!(to_string(x), s);
        }
        assert_eq!(to_radix(255.0, 16), "ff");
        assert_eq!(to_radix(-0.5, 2), "-0.1");
        assert_eq!(to_radix(0.1, 3), "0.0022002200220022002200220022002201");
        assert_eq!(to_radix(1e21, 36), "5v1j4f4ds79m9s");
        assert_eq!(to_radix(1152921504606847232.0, 32), "1000000000080");
    }

    #[test]
    fn fixed_places() {
        assert_eq!(to_fixed(0.5, 0), "1");
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(1.005, 2), "1.00");
        assert_eq!(to_fixed(-1.45, 1), "-1.4");
        assert_eq!(to_fixed(9.995, 2), "9.99");
        assert_eq!(to_fixed(99.5, 0), "100");
        assert_eq!(to_fixed(1e21, 2), "1e+21");
        assert_eq!(to_exponential(12345.0, Some(2)), "1.23e+4");
        assert_eq!(to_exponential(0.00015, None), "1.5e-4");
        assert_eq!(to_precision(123.456, 4), "123.5");
        assert_eq!(to_precision(0.000001234, 2), "0.0000012");
        assert_eq!(to_precision(99.99, 3), "100");
        assert_eq!(to_precision(1234.5, 2), "1.2e+3");
    }

    #[test]
    fn text_to_numbers() {
        let n = |s: &str| from_text(Chars::One(s.as_bytes()));
        assert_eq!(n("  12.5 "), 12.5);
        assert_eq!(n(""), 0.0);
        assert_eq!(n("0x1F"), 31.0);
        assert_eq!(n("-Infinity"), f64::NEG_INFINITY);
        assert!(n("1 2").is_nan());
        assert!(n("1_0").is_nan());
        assert!(n("-0x10").is_nan());
        assert_eq!(n(".5e1"), 5.0);
        assert!(n("e5").is_nan() && n(".").is_nan() && n("inf").is_nan());
        assert_eq!(decimal("3.14abc"), Some((3.14, 4)));
        assert_eq!(parse_radix("20000000000001", 16), 9007199254740992.0 + 0.0);
        assert_eq!(parse_radix("20000000000003", 16), 9007199254740996.0);
    }

    #[test]
    fn wrapping() {
        assert_eq!(to_int32(4294967296.0 + 5.0), 5);
        assert_eq!(to_int32(-1.9), -1);
        assert_eq!(to_int32(2147483648.0), i32::MIN);
        assert_eq!(to_int32(1e300), 0);
        assert_eq!(to_int32(f64::NAN), 0);
        assert_eq!(to_int32(1.8446744073709552e19 + 4096.0), 4096);
    }
}
