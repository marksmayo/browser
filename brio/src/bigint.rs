//! Integers of any size.

use std::cmp::Ordering;

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct BigInt {
    neg: bool,
    /// Least significant first, without zeros at the end.
    mag: Vec<u32>,
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}
fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(a.len() + 1);
    let mut c = 0u64;
    for (i, &x) in a.iter().enumerate() {
        c += x as u64 + b.get(i).copied().unwrap_or(0) as u64;
        out.push(c as u32);
        c >>= 32;
    }
    if c > 0 {
        out.push(c as u32);
    }
    out
}
/// The larger less the smaller.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut c = 0i64;
    for (i, &x) in a.iter().enumerate() {
        c += x as i64 - b.get(i).copied().unwrap_or(0) as i64;
        out.push(c as u32);
        c >>= 32;
    }
    out
}
fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut c = 0u64;
        for (j, &y) in b.iter().enumerate() {
            c += out[i + j] as u64 + x as u64 * y as u64;
            out[i + j] = c as u32;
            c >>= 32;
        }
        out[i + b.len()] = c as u32;
    }
    out
}
fn small_div(a: &[u32], d: u32) -> (Vec<u32>, u32) {
    let mut out = vec![0; a.len()];
    let mut r = 0u64;
    for i in (0..a.len()).rev() {
        r = r << 32 | a[i] as u64;
        out[i] = (r / d as u64) as u32;
        r %= d as u64;
    }
    (out, r as u32)
}
fn div_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if b.len() == 1 {
        let (q, r) = small_div(a, b[0]);
        return (q, vec![r]);
    }
    // Knuth's algorithm D.
    let s = b[b.len() - 1].leading_zeros();
    let b = shl_mag(b, s as usize);
    let mut a = shl_mag(a, s as usize);
    let n = b.len();
    a.push(0);
    if a.len() < n + 1 {
        a.push(0);
    }
    let m = a.len() - n - 1;
    let mut q = vec![0u32; m + 1];
    for j in (0..=m).rev() {
        let top = (a[j + n] as u64) << 32 | a[j + n - 1] as u64;
        let mut h = top / b[n - 1] as u64;
        let mut r = top % b[n - 1] as u64;
        while h > u32::MAX as u64 || h * b[n - 2] as u64 > (r << 32 | a[j + n - 2] as u64) {
            h -= 1;
            r += b[n - 1] as u64;
            if r > u32::MAX as u64 {
                break;
            }
        }
        let mut borrow = 0i64;
        let mut carry = 0u64;
        for i in 0..n {
            carry += h * b[i] as u64;
            borrow += a[i + j] as i64 - (carry as u32) as i64;
            a[i + j] = borrow as u32;
            borrow >>= 32;
            carry >>= 32;
        }
        borrow += a[j + n] as i64 - carry as i64;
        a[j + n] = borrow as u32;
        if borrow < 0 {
            h -= 1;
            let mut c = 0u64;
            for i in 0..n {
                c += a[i + j] as u64 + b[i] as u64;
                a[i + j] = c as u32;
                c >>= 32;
            }
            a[j + n] = a[j + n].wrapping_add(c as u32);
        }
        q[j] = h as u32;
    }
    a.truncate(n);
    (q, shr_mag(&a, s as usize))
}
fn shl_mag(a: &[u32], n: usize) -> Vec<u32> {
    let mut out = vec![0; n / 32];
    let s = n % 32;
    let mut c = 0u64;
    for &x in a {
        c |= (x as u64) << s;
        out.push(c as u32);
        c >>= 32;
    }
    if c > 0 {
        out.push(c as u32);
    }
    out
}
fn shr_mag(a: &[u32], n: usize) -> Vec<u32> {
    if n / 32 >= a.len() {
        return Vec::new();
    }
    let a = &a[n / 32..];
    let s = n % 32;
    let mut out: Vec<u32> = (0..a.len()).map(|i| ((a[i] as u64 | (a.get(i + 1).copied().unwrap_or(0) as u64) << 32) >> s) as u32).collect();
    while out.last() == Some(&0) {
        out.pop();
    }
    out
}

impl BigInt {
    fn new(neg: bool, mut mag: Vec<u32>) -> BigInt {
        while mag.last() == Some(&0) {
            mag.pop();
        }
        BigInt { neg: neg && !mag.is_empty(), mag }
    }
    pub fn from_i64(n: i64) -> BigInt {
        let m = n.unsigned_abs();
        BigInt::new(n < 0, vec![m as u32, (m >> 32) as u32])
    }
    pub fn from_u64(m: u64) -> BigInt {
        BigInt::new(false, vec![m as u32, (m >> 32) as u32])
    }
    /// Of a whole number.
    pub fn from_f64(x: f64) -> BigInt {
        let bits = x.abs().to_bits();
        let e = (bits >> 52) as i32 - 1075;
        let m = bits & ((1 << 52) - 1) | 1 << 52;
        if x == 0.0 {
            return BigInt::default();
        }
        let m = if e < 0 { if e <= -64 { 0 } else { m >> -e } } else { m };
        let b = BigInt::from_u64(m);
        BigInt::new(x < 0.0, if e > 0 { shl_mag(&b.mag, e as usize) } else { b.mag })
    }
    pub fn to_f64(&self) -> f64 {
        let n = self.bits();
        if n == 0 {
            return 0.0;
        }
        if n > 1024 {
            return if self.neg { f64::NEG_INFINITY } else { f64::INFINITY };
        }
        let v = if n <= 64 {
            self.low() as f64
        } else {
            // The top 64 bits, the last of them set if anything was below: that rounds right.
            let s = n - 64;
            let top = shr_mag(&self.mag, s);
            let low = (0..s).any(|i| self.mag[i / 32] >> (i % 32) & 1 == 1);
            let t = BigInt::new(false, top).low() | low as u64;
            t as f64 * 2f64.powi(s as i32)
        };
        if self.neg { -v } else { v }
    }
    fn low(&self) -> u64 {
        self.mag.first().copied().unwrap_or(0) as u64 | (self.mag.get(1).copied().unwrap_or(0) as u64) << 32
    }
    /// The low 64 bits, negative numbers as two's complement.
    pub fn to_u64(&self) -> u64 {
        if self.neg { self.low().wrapping_neg() } else { self.low() }
    }
    pub fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }
    pub fn is_neg(&self) -> bool {
        self.neg
    }
    pub fn bits(&self) -> usize {
        self.mag.last().map_or(0, |t| self.mag.len() * 32 - t.leading_zeros() as usize)
    }

    /// From what may stand in a string: digits with a sign, or 0x, 0o and 0b without.
    pub fn parse(s: &str) -> Option<BigInt> {
        if s.is_empty() {
            return Some(BigInt::default());
        }
        let radix = match s.get(..2).map(|p| p.to_ascii_lowercase()).as_deref() {
            Some("0x") => 16,
            Some("0o") => 8,
            Some("0b") => 2,
            _ => 10,
        };
        if radix != 10 {
            return BigInt::parse_radix(&s[2..], radix);
        }
        let (neg, d) = match s.as_bytes()[0] {
            b'-' => (true, &s[1..]),
            b'+' => (false, &s[1..]),
            _ => (false, s),
        };
        let mut n = BigInt::parse_radix(d, 10)?;
        n.neg = neg && !n.is_zero();
        Some(n)
    }
    pub fn parse_radix(s: &str, radix: u32) -> Option<BigInt> {
        if s.is_empty() {
            return None;
        }
        let mut mag: Vec<u32> = Vec::new();
        // As many digits at a time as fit.
        let step = (31.0 / (radix as f64).log2()) as usize;
        for chunk in s.as_bytes().chunks(step) {
            let mut v = 0u32;
            for &c in chunk {
                v = v * radix + (c as char).to_digit(radix)?;
            }
            let mut c = v as u64;
            let by = radix.pow(chunk.len() as u32) as u64;
            for m in &mut mag {
                c += *m as u64 * by;
                *m = c as u32;
                c >>= 32;
            }
            if c > 0 {
                mag.push(c as u32);
            }
        }
        Some(BigInt::new(false, mag))
    }
    pub fn to_radix(&self, radix: u32) -> String {
        if self.is_zero() {
            return "0".into();
        }
        let step = (31.0 / (radix as f64).log2()) as u32;
        let by = radix.pow(step);
        let mut out = Vec::new();
        let mut m = self.mag.clone();
        while !m.is_empty() {
            let (q, mut r) = small_div(&m, by);
            m = q;
            while m.last() == Some(&0) {
                m.pop();
            }
            for _ in 0..step {
                out.push(char::from_digit(r % radix, radix).unwrap());
                r /= radix;
                if m.is_empty() && r == 0 {
                    break;
                }
            }
        }
        if self.neg {
            out.push('-');
        }
        out.iter().rev().collect()
    }

    pub fn neg(&self) -> BigInt {
        BigInt::new(!self.neg, self.mag.clone())
    }
    pub fn add(&self, o: &BigInt) -> BigInt {
        if self.neg == o.neg {
            return BigInt::new(self.neg, add_mag(&self.mag, &o.mag));
        }
        match cmp_mag(&self.mag, &o.mag) {
            Ordering::Less => BigInt::new(o.neg, sub_mag(&o.mag, &self.mag)),
            _ => BigInt::new(self.neg, sub_mag(&self.mag, &o.mag)),
        }
    }
    pub fn sub(&self, o: &BigInt) -> BigInt {
        self.add(&o.neg())
    }
    pub fn mul(&self, o: &BigInt) -> BigInt {
        BigInt::new(self.neg != o.neg, mul_mag(&self.mag, &o.mag))
    }
    /// Quotient, rounded towards zero, and remainder. The divisor is not zero.
    pub fn div_rem(&self, o: &BigInt) -> (BigInt, BigInt) {
        let (q, r) = div_mag(&self.mag, &o.mag);
        (BigInt::new(self.neg != o.neg, q), BigInt::new(self.neg, r))
    }
    pub fn pow(&self, mut n: u64) -> BigInt {
        let mut out = BigInt::from_i64(1);
        let mut b = self.clone();
        while n > 0 {
            if n & 1 == 1 {
                out = out.mul(&b);
            }
            n >>= 1;
            if n > 0 {
                b = b.mul(&b);
            }
        }
        out
    }
    pub fn shl(&self, n: usize) -> BigInt {
        BigInt::new(self.neg, shl_mag(&self.mag, n))
    }
    pub fn shr(&self, n: usize) -> BigInt {
        let r = BigInt::new(self.neg, shr_mag(&self.mag, n));
        // Rounded down, not towards zero.
        let lost = self.neg && (n >= self.bits() || (0..n).any(|i| self.mag[i / 32] >> (i % 32) & 1 == 1));
        if lost { r.sub(&BigInt::from_i64(1)) } else { r }
    }
    fn twos(&self, n: usize) -> Vec<u32> {
        let mut v = self.mag.clone();
        v.resize(n, 0);
        if self.neg {
            let mut c = 1u64;
            for x in &mut v {
                c += !*x as u64;
                *x = c as u32;
                c >>= 32;
            }
        }
        v
    }
    fn from_twos(mut v: Vec<u32>) -> BigInt {
        let neg = v.last().is_some_and(|x| x >> 31 == 1);
        if neg {
            let mut c = 1u64;
            for x in &mut v {
                c += !*x as u64;
                *x = c as u32;
                c >>= 32;
            }
        }
        BigInt::new(neg, v)
    }
    pub fn bitwise(&self, o: &BigInt, f: impl Fn(u32, u32) -> u32) -> BigInt {
        let n = self.mag.len().max(o.mag.len()) + 1;
        BigInt::from_twos(self.twos(n).into_iter().zip(o.twos(n)).map(|(a, b)| f(a, b)).collect())
    }
    pub fn not(&self) -> BigInt {
        self.neg().sub(&BigInt::from_i64(1))
    }
    pub fn as_uint(&self, bits: usize) -> BigInt {
        if !self.neg && self.bits() <= bits {
            return self.clone();
        }
        let mut v = self.twos(bits / 32 + 1);
        if let Some(t) = v.last_mut() {
            *t &= (1u64 << (bits % 32)).wrapping_sub(1) as u32;
        }
        BigInt::new(false, v)
    }
    pub fn as_int(&self, bits: usize) -> BigInt {
        if bits == 0 {
            return BigInt::default();
        }
        let u = self.as_uint(bits);
        if u.bits() == bits { u.sub(&BigInt::from_i64(1).shl(bits)) } else { u }
    }
    pub fn cmp_f64(&self, x: f64) -> Option<Ordering> {
        if x.is_nan() {
            return None;
        }
        if x.is_infinite() {
            return Some(if x > 0.0 { Ordering::Less } else { Ordering::Greater });
        }
        Some(self.cmp(&BigInt::from_f64(x.trunc())).then_with(|| 0f64.partial_cmp(&(x - x.trunc())).unwrap()))
    }
}

impl std::fmt::Display for BigInt {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.to_radix(10))
    }
}
impl PartialOrd for BigInt {
    fn partial_cmp(&self, o: &BigInt) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for BigInt {
    fn cmp(&self, o: &BigInt) -> Ordering {
        match (self.neg, o.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &o.mag),
            _ => cmp_mag(&o.mag, &self.mag),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &str) -> BigInt {
        BigInt::parse(s).unwrap()
    }

    #[test]
    fn arithmetic() {
        let x = b("123456789012345678901234567890");
        let y = b("-987654321098765432109876543210");
        assert_eq!(x.add(&y).to_string(), "-864197532086419753208641975320");
        assert_eq!(x.sub(&y).to_string(), "1111111110111111111011111111100");
        assert_eq!(x.mul(&y).to_string(), "-121932631137021795226185032733622923332237463801111263526900");
        let (q, r) = y.div_rem(&x);
        assert_eq!((q.to_string().as_str(), r.to_string().as_str()), ("-8", "-9000000000900000000090"));
        assert_eq!(b("2").pow(200).to_string(), "1606938044258990275541962092341162602522202993782792835301376");
        let big = b("7").pow(300);
        let d = b("3").pow(97);
        let (q, r) = big.div_rem(&d);
        assert_eq!(q.mul(&d).add(&r), big);
        assert!(r < d);
    }

    #[test]
    fn bits() {
        assert_eq!(b("-5").shr(1).to_string(), "-3");
        assert_eq!(b("-1").shr(100).to_string(), "-1");
        assert_eq!(b("5").shl(70).shr(70).to_string(), "5");
        assert_eq!(b("-6").bitwise(&b("11"), |a, b| a & b).to_string(), "10");
        assert_eq!(b("-6").bitwise(&b("1"), |a, b| a | b).to_string(), "-5");
        assert_eq!(b("6").not().to_string(), "-7");
        assert_eq!(b("-1").as_uint(64).to_string(), "18446744073709551615");
        assert_eq!(b("255").as_int(8).to_string(), "-1");
        assert_eq!(b("128").as_int(8).to_string(), "-128");
        assert_eq!(b("-129").as_int(8).to_string(), "127");
    }

    #[test]
    fn conversions() {
        assert_eq!(b("0xff").to_string(), "255");
        assert_eq!(b("0b101").to_radix(2), "101");
        assert!(BigInt::parse("1x").is_none() && BigInt::parse("-0x1").is_none());
        assert_eq!(BigInt::from_f64(1e30).to_string(), "1000000000000000019884624838656");
        assert_eq!(b("1000000000000000019884624838656").to_f64(), 1e30);
        assert_eq!(b("9007199254740993").to_f64(), 9007199254740992.0);
        assert_eq!(b("5").cmp_f64(5.5), Some(Ordering::Less));
        assert_eq!(b("-5").cmp_f64(-5.5), Some(Ordering::Greater));
        assert_eq!(BigInt::from_f64(0.0), BigInt::default());
    }
}
