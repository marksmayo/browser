//! Number, BigInt and Math.

use crate::bigint::BigInt;
use crate::number;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;

fn this_num(vm: &mut Vm, v: Value) -> Res<f64> {
    if v.is_num() {
        return Ok(v.as_num());
    }
    match v.to_obj().filter(|o| o.class == Class::Number).and_then(|o| o.prim()) {
        Some(n) => Ok(n.as_num()),
        None => vm.incompatible("Number.prototype.valueOf", v),
    }
}
fn this_big(vm: &mut Vm, v: Value) -> Res {
    if v.is_big() {
        return Ok(v);
    }
    match v.to_obj().filter(|o| o.class == Class::BigInt).and_then(|o| o.prim()) {
        Some(n) => Ok(n),
        None => vm.incompatible("BigInt.prototype.valueOf", v),
    }
}
impl Vm {
    pub fn to_big(&mut self, v: Value) -> Res {
        let p = self.to_prim(v, crate::convert::Hint::Number)?;
        if p.is_big() {
            return Ok(p);
        }
        if p.is_bool() {
            return Ok(self.big(BigInt::from_i64((p == TRUE) as i64)));
        }
        if p.is_str() {
            return match self.parse_big(p.as_str()) {
                Some(b) => Ok(self.big(b)),
                None => {
                    let s = p.as_str().to_string();
                    self.syntax_err(&format!("Cannot convert {s} to a BigInt"))
                }
            };
        }
        let s = self.show(p);
        self.type_err(&format!("Cannot convert {s} to a BigInt"))
    }
}

/// Digits in groups of three.
pub fn grouped(s: &str) -> String {
    let (sign, s) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (int, rest) = s.find('.').map_or((s, ""), |i| s.split_at(i));
    let mut out = String::from(sign);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out + rest
}
fn locale_text(x: f64, least: usize, most: usize) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "\u{221e}" } else { "-\u{221e}" }.into();
    }
    let mut s = number::to_fixed(x, most);
    if s.contains('.') {
        let keep = s.find('.').unwrap() + 1 + least;
        while s.len() > keep && s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    grouped(&s)
}

fn digits(vm: &mut Vm, v: Value, lo: f64, hi: f64, name: &str) -> Res<usize> {
    let n = vm.to_int(v)?;
    if n < lo || n > hi {
        return vm.range_err(&format!("{name}() argument must be between {lo} and {hi}"));
    }
    Ok(n as usize)
}

fn math(vm: &mut Vm, args: Args, f: fn(f64) -> f64) -> Res {
    let v = args.get(0);
    let x = if v.is_num() { v.as_num() } else { vm.to_num(v)? };
    Ok(Value::num(f(x)))
}

pub fn setup(vm: &mut Vm) {
    let mut r = vm.realm;
    let global = r.global;
    let up = r.proto(P::Object);
    let p = vm.object_of(Class::Number, Some(up), Data::Prim(Value::int(0)));
    r.set_proto(P::Number, p);
    let c = vm.constructor(P::Number, "Number", 1, |vm, _, args| {
        let n = if args.n == 0 {
            Value::int(0)
        } else {
            let v = vm.to_numeric(args.get(0))?;
            if v.is_big() { Value::num(v.as_big().n.to_f64()) } else { v }
        };
        if vm.new_target.is_undef() {
            return Ok(n);
        }
        vm.object_for(vm.new_target, P::Number, Class::Number, Data::Prim(n)).map(Value::obj)
    });
    for (n, v) in [
        ("EPSILON", f64::EPSILON),
        ("MAX_SAFE_INTEGER", 9007199254740991.0),
        ("MIN_SAFE_INTEGER", -9007199254740991.0),
        ("MAX_VALUE", f64::MAX),
        ("MIN_VALUE", 5e-324),
        ("NaN", f64::NAN),
        ("POSITIVE_INFINITY", f64::INFINITY),
        ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
    ] {
        vm.put_name(c, n, Value::num(v), 0);
    }
    let whole = |v: Value| v.is_num() && v.as_num().is_finite() && v.as_num().trunc() == v.as_num();
    let _ = whole;
    vm.methods_on(
        c,
        &[
            ("isFinite", 1, |_, _, args| Ok(Value::bool(args.get(0).is_num() && args.get(0).as_num().is_finite()))),
            ("isNaN", 1, |_, _, args| Ok(Value::bool(args.get(0).is_num() && args.get(0).as_num().is_nan()))),
            ("isInteger", 1, |_, _, args| {
                let v = args.get(0);
                Ok(Value::bool(v.is_num() && v.as_num().is_finite() && v.as_num().trunc() == v.as_num()))
            }),
            ("isSafeInteger", 1, |_, _, args| {
                let v = args.get(0);
                Ok(Value::bool(v.is_num() && v.as_num().trunc() == v.as_num() && v.as_num().abs() <= 9007199254740991.0))
            }),
        ],
    );
    let f = vm.method_on(global, "parseFloat", 1, |vm, _, args| {
        if args.get(0).is_int() {
            return Ok(args.get(0));
        }
        let s = vm.to_str(args.get(0))?.chars();
        let (a, b) = number::trimmed(s, true, false);
        let t = s.slice(a, b).to_string();
        Ok(number::decimal(&t).map_or(Value::double(f64::NAN), |d| Value::num(d.0)))
    });
    vm.put_name(c, "parseFloat", f, HIDDEN);
    let f = vm.method_on(global, "parseInt", 2, |vm, _, args| {
        if args.get(0).is_int() && args.n == 1 {
            return Ok(args.get(0));
        }
        let s = vm.to_str(args.get(0))?.chars();
        let mut radix = vm.to_i32(args.get(1))?;
        let (a, b) = number::trimmed(s, true, false);
        let t = s.slice(a, b).to_string();
        let (neg, mut t) = match t.as_bytes().first() {
            Some(b'-') => (true, &t[1..]),
            Some(b'+') => (false, &t[1..]),
            _ => (false, &t[..]),
        };
        if radix != 0 && !(2..=36).contains(&radix) {
            return Ok(Value::double(f64::NAN));
        }
        if (radix == 0 || radix == 16) && (t.starts_with("0x") || t.starts_with("0X")) {
            t = &t[2..];
            radix = 16;
        }
        let radix = if radix == 0 { 10 } else { radix as u32 };
        let end = t.find(|c: char| !c.is_digit(radix)).unwrap_or(t.len());
        if end == 0 {
            return Ok(Value::double(f64::NAN));
        }
        let n = number::parse_radix(&t[..end], radix);
        Ok(Value::num(if neg { -n } else { n }))
    });
    vm.put_name(c, "parseInt", f, HIDDEN);
    vm.methods_on(
        global,
        &[
            ("isFinite", 1, |vm, _, args| Ok(Value::bool(vm.to_num(args.get(0))?.is_finite()))),
            ("isNaN", 1, |vm, _, args| Ok(Value::bool(vm.to_num(args.get(0))?.is_nan()))),
        ],
    );
    vm.methods_on(
        p,
        &[
            ("toExponential", 1, |vm, this, args| {
                let x = this_num(vm, this)?;
                let n = vm.to_int(args.get(0))?;
                if !x.is_finite() {
                    return Ok(vm.str(&number::to_string(x)));
                }
                if !(0.0..=100.0).contains(&n) {
                    return vm.range_err("toExponential() argument must be between 0 and 100");
                }
                Ok(vm.str(&number::to_exponential(x, if args.get(0).is_undef() { None } else { Some(n as usize) })))
            }),
            ("toFixed", 1, |vm, this, args| {
                let x = this_num(vm, this)?;
                let n = digits(vm, args.get(0), 0.0, 100.0, "toFixed")?;
                Ok(vm.str(&if x.is_finite() && x.abs() < 1e21 { number::to_fixed(x, n) } else { number::to_string(x) }))
            }),
            ("toLocaleString", 0, |vm, this, args| {
                let x = this_num(vm, this)?;
                let (mut least, mut most) = (0, 3);
                if let Some(o) = args.get(1).to_obj() {
                    let v = vm.get_name(o, "minimumFractionDigits")?;
                    if !v.is_undef() {
                        least = digits(vm, v, 0.0, 100.0, "minimumFractionDigits")?;
                        most = most.max(least);
                    }
                    let v = vm.get_name(o, "maximumFractionDigits")?;
                    if !v.is_undef() {
                        most = digits(vm, v, least as f64, 100.0, "maximumFractionDigits")?;
                    }
                }
                Ok(vm.str(&locale_text(x, least, most)))
            }),
            ("toPrecision", 1, |vm, this, args| {
                let x = this_num(vm, this)?;
                if args.get(0).is_undef() {
                    return Ok(vm.str(&number::to_string(x)));
                }
                let n = vm.to_int(args.get(0))?;
                if !x.is_finite() {
                    return Ok(vm.str(&number::to_string(x)));
                }
                if !(1.0..=100.0).contains(&n) {
                    return vm.range_err("toPrecision() argument must be between 1 and 100");
                }
                Ok(vm.str(&number::to_precision(x, n as usize)))
            }),
            ("toString", 1, |vm, this, args| {
                let x = this_num(vm, this)?;
                let radix = if args.get(0).is_undef() { 10.0 } else { vm.to_int(args.get(0))? };
                if !(2.0..=36.0).contains(&radix) {
                    return vm.range_err("toString() radix must be between 2 and 36");
                }
                if radix == 10.0 {
                    return Ok(vm.num_text(Value::num(x)));
                }
                Ok(vm.str(&number::to_radix(x, radix as u32)))
            }),
            ("valueOf", 0, |vm, this, _| this_num(vm, this).map(Value::num)),
        ],
    );

    // BigInt.
    let bp = vm.proto_object(P::BigInt, P::Object);
    let bc = vm.constructor(P::BigInt, "BigInt", 1, |vm, _, args| {
        if !vm.new_target.is_undef() {
            return vm.type_err("BigInt is not a constructor");
        }
        let p = vm.to_prim(args.get(0), crate::convert::Hint::Number)?;
        if p.is_num() {
            let x = p.as_num();
            if !x.is_finite() || x.trunc() != x {
                let s = number::to_string(x);
                return vm.range_err(&format!("The number {s} cannot be converted to a BigInt because it is not an integer"));
            }
            return Ok(vm.big(BigInt::from_f64(x)));
        }
        vm.to_big(p)
    });
    fn wrap(vm: &mut Vm, args: Args, signed: bool) -> Res {
        let n = vm.to_index(args.get(0))?;
        let b = vm.to_big(args.get(1))?;
        let r = if signed { b.as_big().n.as_int(n) } else { b.as_big().n.as_uint(n) };
        Ok(vm.big(r))
    }
    vm.methods_on(bc, &[("asIntN", 2, |vm, _, args| wrap(vm, args, true)), ("asUintN", 2, |vm, _, args| wrap(vm, args, false))]);
    vm.methods_on(
        bp,
        &[
            ("toLocaleString", 0, |vm, this, _| {
                let b = this_big(vm, this)?;
                Ok(vm.str(&grouped(&b.as_big().n.to_radix(10))))
            }),
            ("toString", 0, |vm, this, args| {
                let b = this_big(vm, this)?;
                let radix = if args.get(0).is_undef() { 10.0 } else { vm.to_int(args.get(0))? };
                if !(2.0..=36.0).contains(&radix) {
                    return vm.range_err("toString() radix must be between 2 and 36");
                }
                Ok(vm.str(&b.as_big().n.to_radix(radix as u32)))
            }),
            ("valueOf", 0, |vm, this, _| this_big(vm, this)),
        ],
    );
    vm.tag(bp, "BigInt");

    // Math.
    use std::f64::consts as k;
    let m = vm.object();
    vm.put_name(global, "Math", Value::obj(m), HIDDEN);
    vm.tag(m, "Math");
    for (n, v) in [("E", k::E), ("LN10", k::LN_10), ("LN2", k::LN_2), ("LOG10E", k::LOG10_E), ("LOG2E", k::LOG2_E), ("PI", k::PI), ("SQRT1_2", k::FRAC_1_SQRT_2), ("SQRT2", k::SQRT_2)] {
        vm.put_name(m, n, Value::double(v), 0);
    }
    macro_rules! one {
        ($($n:literal $f:expr),* $(,)?) => { vm.methods_on(m, &[$(($n, 1, |vm, _, args| math(vm, args, $f))),*]) };
    }
    one!(
        "acos" f64::acos, "acosh" f64::acosh, "asin" f64::asin, "asinh" |x| if x == 0.0 || !x.is_finite() { x } else { x.asinh() }, "atan" f64::atan, "atanh" |x| if x == 0.0 { x } else { x.atanh() },
        "cbrt" f64::cbrt, "ceil" f64::ceil, "clz32" |x| (number::to_int32(x) as u32).leading_zeros() as f64, "cos" f64::cos, "cosh" f64::cosh, "exp" f64::exp,
        "expm1" f64::exp_m1, "fround" |x| x as f32 as f64, "f16round" |x| super::typed::half_to_f64(super::typed::f64_to_half(x)), "log" f64::ln, "log10" f64::log10, "log1p" f64::ln_1p, "log2" f64::log2,
        "sign" |x| if x.is_nan() || x == 0.0 { x } else { x.signum() }, "sin" f64::sin, "sinh" f64::sinh, "tan" f64::tan, "tanh" f64::tanh, "trunc" f64::trunc,
    );
    vm.methods_on(
        m,
        &[
            ("abs", 1, |vm, _, args| {
                let v = args.get(0);
                if v.is_int() && v.as_int() != i32::MIN {
                    return Ok(Value::int(v.as_int().abs()));
                }
                math(vm, args, f64::abs)
            }),
            ("floor", 1, |vm, _, args| if args.get(0).is_int() { Ok(args.get(0)) } else { math(vm, args, f64::floor) }),
            ("sqrt", 1, |vm, _, args| math(vm, args, f64::sqrt)),
            ("round", 1, |vm, _, args| {
                math(vm, args, |x| {
                    let f = x.floor();
                    if x - f >= 0.5 { (f + 1.0).copysign(x) } else { f }
                })
            }),
            ("atan2", 2, |vm, _, args| {
                let y = vm.to_num(args.get(0))?;
                let x = vm.to_num(args.get(1))?;
                Ok(Value::num(y.atan2(x)))
            }),
            ("hypot", 2, |vm, _, args| {
                let mut l = Vec::new();
                for &v in args.all() {
                    l.push(vm.to_num(v)?.abs());
                }
                let top = l.iter().copied().fold(0.0, f64::max);
                if l.iter().any(|x| x.is_infinite()) {
                    return Ok(Value::double(f64::INFINITY));
                }
                if l.iter().any(|x| x.is_nan()) || top == 0.0 {
                    return Ok(Value::num(if top == 0.0 && !l.iter().any(|x| x.is_nan()) { 0.0 } else { f64::NAN }));
                }
                // With what gets lost in adding carried along.
                let (mut sum, mut lost) = (0.0, 0.0);
                for x in l {
                    let y = (x / top) * (x / top) - lost;
                    let t = sum + y;
                    lost = (t - sum) - y;
                    sum = t;
                }
                Ok(Value::num(f64::sqrt(sum) * top))
            }),
            ("sumPrecise", 1, |vm, _, args| {
                if args.get(0).is_nullish() {
                    return vm.type_err("Math.sumPrecise needs something to iterate over");
                }
                let mut sum = Exact::default();
                vm.iterate(args.get(0), |vm, v| {
                    if !v.is_num() {
                        return vm.type_err("Math.sumPrecise adds only numbers");
                    }
                    sum.add(v.as_num());
                    Ok(())
                })?;
                Ok(Value::num(sum.value()))
            }),
            ("imul", 2, |vm, _, args| {
                let x = vm.to_i32(args.get(0))?;
                Ok(Value::int(x.wrapping_mul(vm.to_i32(args.get(1))?)))
            }),
            ("max", 2, |vm, _, args| {
                let mut m = f64::NEG_INFINITY;
                for &v in args.all() {
                    let x = vm.to_num(v)?;
                    if x.is_nan() || m.is_nan() {
                        m = f64::NAN;
                    } else if x > m || (x == 0.0 && m == 0.0 && !x.is_sign_negative()) {
                        m = x;
                    }
                }
                Ok(Value::num(m))
            }),
            ("min", 2, |vm, _, args| {
                let mut m = f64::INFINITY;
                for &v in args.all() {
                    let x = vm.to_num(v)?;
                    if x.is_nan() || m.is_nan() {
                        m = f64::NAN;
                    } else if x < m || (x == 0.0 && m == 0.0 && x.is_sign_negative()) {
                        m = x;
                    }
                }
                Ok(Value::num(m))
            }),
            ("pow", 2, |vm, _, args| {
                let x = vm.to_num(args.get(0))?;
                let y = vm.to_num(args.get(1))?;
                Ok(Value::num(crate::convert::power(x, y)))
            }),
            ("random", 0, |vm, _, _| Ok(Value::double(vm.random()))),
        ],
    );
}

/// A sum of numbers without any rounding, until it is asked for.
struct Exact {
    /// In base 2^32, from the smallest a number can be (2^-1074) up; not carried over at once.
    at: [i64; 70],
    /// How many were added since the last carrying over.
    since: u32,
    /// What infinities and NaN come to. And have there been only noughts below nothing?
    odd: f64,
    least: bool,
}

impl Default for Exact {
    fn default() -> Exact {
        Exact { at: [0; 70], since: 0, odd: 0.0, least: true }
    }
}

impl Exact {
    fn add(&mut self, x: f64) {
        if !x.is_finite() {
            self.odd += x;
            return;
        }
        self.least &= x == 0.0 && x.is_sign_negative();
        let bits = x.to_bits();
        let e = (bits >> 52 & 0x7FF) as usize;
        let m = bits & ((1 << 52) - 1) | if e > 0 { 1 << 52 } else { 0 };
        let e = e.max(1) - 1;
        let m = (m as u128) << (e % 32);
        for i in 0..3 {
            let d = (m >> (32 * i) & 0xFFFF_FFFF) as i64;
            self.at[e / 32 + i] += if x < 0.0 { -d } else { d };
        }
        self.since += 1;
        if self.since == 1 << 30 {
            self.carry();
        }
    }
    fn carry(&mut self) {
        self.since = 0;
        for i in 0..self.at.len() - 1 {
            self.at[i + 1] += self.at[i] >> 32;
            self.at[i] &= 0xFFFF_FFFF;
        }
    }
    fn value(mut self) -> f64 {
        // (The sum of infinities is NaN if they are not all alike.)
        if self.odd != 0.0 {
            return self.odd;
        }
        if self.least {
            return -0.0;
        }
        self.carry();
        let neg = self.at[self.at.len() - 1] < 0;
        if neg {
            self.at.iter_mut().for_each(|d| *d = -*d);
            self.carry();
        }
        let bit = |i: usize| (self.at[i / 32] >> (i % 32) & 1) as u64;
        let Some(top) = (0..self.at.len() * 32).rev().find(|&i| bit(i) == 1) else { return 0.0 };
        let low = top.saturating_sub(52);
        let mut m = (low..=top).rev().fold(0, |m, i| m << 1 | bit(i));
        if low > 0 && bit(low - 1) == 1 && (m & 1 == 1 || (0..low - 1).any(|i| bit(i) == 1)) {
            m += 1;
        }
        // The bits of a number go on counting from the small ones without a whole to the others.
        let bits = ((low as u64) << 52) + m;
        let x = if bits >= 0x7FF << 52 { f64::INFINITY } else { f64::from_bits(bits) };
        if neg { -x } else { x }
    }
}

#[cfg(test)]
mod tests {
    use super::Exact;

    fn sum(of: &[f64]) -> f64 {
        let mut s = Exact::default();
        of.iter().for_each(|&x| s.add(x));
        s.value()
    }

    #[test]
    fn sums_are_exact() {
        assert_eq!(sum(&[1e20, 0.1, -1e20]), 0.1);
        assert_eq!(sum(&[1e308, 1e308, 0.1, 0.1, 1e30, 0.1, -1e30, -1e308, -1e308]), 0.30000000000000004);
        assert_eq!((sum(&[f64::MAX, f64::MAX]), sum(&[-f64::MAX, -1e300])), (f64::INFINITY, f64::NEG_INFINITY));
        assert_eq!(sum(&[5e-324, 5e-324, -2.2250738585072014e-308]), -f64::from_bits((1 << 52) - 2));
        assert_eq!(sum(&[1.0, f64::EPSILON / 2.0]), 1.0);
        assert_eq!(sum(&[1.0, f64::EPSILON / 2.0, 5e-324]), 1.0 + f64::EPSILON);
        assert_eq!(sum(&[9007199254740991.0, 0.5]), 9007199254740992.0);
        assert!(sum(&[]).is_sign_negative() && sum(&[-0.0]).is_sign_negative() && !sum(&[-0.0, 0.0]).is_sign_negative() && !sum(&[1.0, -1.0]).is_sign_negative());
        assert!(sum(&[f64::INFINITY, f64::NEG_INFINITY, 1.0]).is_nan() && sum(&[f64::NAN]).is_nan() && sum(&[f64::INFINITY, 1.0]) == f64::INFINITY);
    }
}
