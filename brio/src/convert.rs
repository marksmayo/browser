//! From one type to another, and the operators that do so.

use crate::ast::BinOp;
use crate::atoms::*;
use crate::bigint::BigInt;
use crate::heap::LIVE;
use crate::number;
use crate::value::*;
use crate::vm::Vm;
use std::cmp::Ordering;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    Any,
    Number,
    String,
}

impl Vm {
    pub fn big(&mut self, n: BigInt) -> Value {
        self.core.heap.since += 32 + n.bits() / 8;
        Value::big(self.core.heap.bigs.alloc(Big { mark: LIVE, n }))
    }

    #[inline]
    pub fn truthy(&self, v: Value) -> bool {
        if v.is_bool() {
            return v == TRUE;
        }
        if v.is_obj() {
            return !v.as_obj().has(MASQUERADES);
        }
        if v.is_num() {
            let n = v.as_num();
            return n != 0.0 && !n.is_nan();
        }
        if v.is_str() {
            return !v.as_str().is_empty();
        }
        if v.is_big() {
            return !v.as_big().n.is_zero();
        }
        v.is_sym()
    }

    pub fn to_prim(&mut self, v: Value, hint: Hint) -> Res {
        let Some(o) = v.to_obj() else { return Ok(v) };
        if let Some(f) = self.method(v, sym::TO_PRIMITIVE)? {
            let h = match hint {
                Hint::Any => a::DEFAULT,
                Hint::Number => a::NUMBER,
                Hint::String => a::STRING,
            };
            let h = self.key_value(h);
            let r = self.call(f, v, &[h])?;
            return if r.is_obj() { self.type_err("Cannot convert object to primitive value") } else { Ok(r) };
        }
        let order = if hint == Hint::String { [a::TO_STRING, a::VALUE_OF] } else { [a::VALUE_OF, a::TO_STRING] };
        for k in order {
            let f = self.get(o, k)?;
            if f.is_callable() {
                let r = self.call(f, v, &[])?;
                if !r.is_obj() {
                    return Ok(r);
                }
            }
        }
        self.type_err("Cannot convert object to primitive value")
    }

    #[inline]
    pub fn to_num(&mut self, v: Value) -> Res<f64> {
        if v.is_num() { Ok(v.as_num()) } else { self.to_num_slow(v) }
    }
    fn to_num_slow(&mut self, v: Value) -> Res<f64> {
        if v.is_str() {
            return Ok(number::from_text(v.as_str().chars()));
        }
        if v.is_undef() {
            return Ok(f64::NAN);
        }
        if v == TRUE {
            return Ok(1.0);
        }
        if v.is_null() || v == FALSE {
            return Ok(0.0);
        }
        if v.is_sym() {
            return self.type_err("Cannot convert a Symbol value to a number");
        }
        if v.is_big() {
            return self.type_err("Cannot convert a BigInt value to a number");
        }
        let p = self.to_prim(v, Hint::Number)?;
        self.to_num(p)
    }
    /// A number or a big integer.
    pub fn to_numeric(&mut self, v: Value) -> Res {
        if v.is_num() {
            return Ok(v);
        }
        let p = self.to_prim(v, Hint::Number)?;
        if p.is_big() { Ok(p) } else { self.to_num(p).map(Value::num) }
    }
    pub fn to_i32(&mut self, v: Value) -> Res<i32> {
        if v.is_int() { Ok(v.as_int()) } else { self.to_num(v).map(number::to_int32) }
    }
    /// A whole number or an infinity.
    pub fn to_int(&mut self, v: Value) -> Res<f64> {
        if v.is_int() {
            return Ok(v.as_int() as f64);
        }
        let n = self.to_num(v)?;
        Ok(if n.is_nan() { 0.0 } else { n.trunc() + 0.0 })
    }
    pub fn to_length(&mut self, v: Value) -> Res<f64> {
        Ok(self.to_int(v)?.clamp(0.0, 9007199254740991.0))
    }
    /// A relative position, as many methods take: from the end if negative.
    pub fn to_pos(&mut self, v: Value, len: f64, or: f64) -> Res<f64> {
        if v.is_undef() {
            return Ok(or);
        }
        let n = self.to_int(v)?;
        Ok(if n < 0.0 { (len + n).max(0.0) } else { n.min(len) })
    }
    pub fn to_index(&mut self, v: Value) -> Res<usize> {
        let n = self.to_int(v)?;
        if !(0.0..=9007199254740991.0).contains(&n) { self.range_err("Invalid index") } else { Ok(n as usize) }
    }
    pub fn length_of(&mut self, o: Gc<Obj>) -> Res<f64> {
        if o.class == Class::Array {
            return Ok(o.len as f64);
        }
        let v = self.get(o, a::LENGTH)?;
        self.to_length(v)
    }

    pub fn num_text(&mut self, v: Value) -> Value {
        if v.is_int() {
            let i = v.as_int();
            if (0..10).contains(&i) {
                return Value::str(self.chars[48 + i as usize]);
            }
            let mut buf = [0u8; 11];
            let mut at = 11;
            let mut n = i.unsigned_abs();
            loop {
                at -= 1;
                buf[at] = 48 + (n % 10) as u8;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
            if i < 0 {
                at -= 1;
                buf[at] = b'-';
            }
            return Value::str(self.core.heap.str(Text::One(buf[at..].into()), 11 - at));
        }
        self.str(&number::to_string(v.as_num()))
    }
    #[inline]
    pub fn to_str(&mut self, v: Value) -> Res<Gc<Str>> {
        if v.is_str() { Ok(v.as_str()) } else { self.to_str_slow(v) }
    }
    fn to_str_slow(&mut self, v: Value) -> Res<Gc<Str>> {
        if v.is_num() {
            return Ok(self.num_text(v).as_str());
        }
        let k = if v.is_undef() {
            a::UNDEFINED
        } else if v.is_null() {
            a::NULL
        } else if v == TRUE {
            a::TRUE
        } else if v == FALSE {
            a::FALSE
        } else if v.is_sym() {
            return self.type_err("Cannot convert a Symbol value to a string");
        } else if v.is_big() {
            let s = v.as_big().n.to_string();
            return Ok(self.core.text(&s));
        } else {
            let p = self.to_prim(v, Hint::String)?;
            return self.to_str(p);
        };
        Ok(self.core.atoms.list[k.0 as usize].as_str())
    }
    pub fn to_text(&mut self, v: Value) -> Res<String> {
        Ok(self.to_str(v)?.to_string())
    }
    #[inline]
    pub fn to_key(&mut self, v: Value) -> Res<Key> {
        if v.is_int() && v.as_int() >= 0 {
            return Ok(Key::index(v.as_int() as u32));
        }
        if v.is_str() {
            return Ok(self.core.key_of(v.as_str()));
        }
        if v.is_sym() {
            return Ok(v.as_sym().key);
        }
        if v.is_double() {
            let n = v.as_num();
            if n >= 0.0 && n < 2147483648.0 && n.trunc() == n {
                return Ok(Key::index(n as u32));
            }
        }
        let p = self.to_prim(v, Hint::String)?;
        if p.is_sym() {
            return Ok(p.as_sym().key);
        }
        let s = self.to_str(p)?;
        Ok(self.core.key_of(s))
    }
    pub fn key_num(&mut self, n: f64) -> Key {
        if n >= 0.0 && n < 2147483648.0 {
            return Key::index(n as u32);
        }
        self.core.intern_str(&number::to_string(n))
    }

    pub fn to_object(&mut self, v: Value) -> Res<Gc<Obj>> {
        if v.is_obj() {
            return Ok(v.as_obj());
        }
        let class = if v.is_str() {
            Class::String
        } else if v.is_num() {
            Class::Number
        } else if v.is_bool() {
            Class::Boolean
        } else if v.is_sym() {
            Class::Symbol
        } else if v.is_big() {
            Class::BigInt
        } else {
            return self.type_err("Cannot convert undefined or null to object");
        };
        let p = self.proto_of_prim(v);
        let mut o = self.object_of(class, p, Data::Prim(v));
        if class == Class::String {
            o.flags |= EXOTIC;
        }
        Ok(o)
    }

    pub fn type_of(&self, v: Value) -> Key {
        if v.is_num() {
            a::NUMBER
        } else if v.is_str() {
            a::STRING
        } else if v.is_undef() || v.is_empty() {
            a::UNDEFINED
        } else if v.is_bool() {
            a::BOOLEAN
        } else if v.is_obj() {
            let o = v.as_obj();
            if o.has(MASQUERADES) { a::UNDEFINED } else if o.has(CALLABLE) { a::FUNCTION } else { a::OBJECT }
        } else if v.is_sym() {
            a::SYMBOL
        } else if v.is_big() {
            a::BIGINT
        } else {
            a::OBJECT
        }
    }

    // Comparing.

    pub fn same_str(x: Gc<Str>, y: Gc<Str>) -> bool {
        if x == y {
            return true;
        }
        if x.len != y.len {
            return false;
        }
        if x.key != Key::NONE && y.key != Key::NONE {
            return x.key == y.key;
        }
        x.chars().same(y.chars())
    }
    #[inline]
    pub fn strict_eq(&self, x: Value, y: Value) -> bool {
        if x.is_num() && y.is_num() {
            return x.as_num() == y.as_num();
        }
        if x == y {
            return true;
        }
        if x.is_str() && y.is_str() {
            return Self::same_str(x.as_str(), y.as_str());
        }
        x.is_big() && y.is_big() && x.as_big().n == y.as_big().n
    }
    pub fn same_value(&self, x: Value, y: Value) -> bool {
        if x.is_num() && y.is_num() {
            let (p, q) = (x.as_num(), y.as_num());
            return p.to_bits() == q.to_bits() || (p.is_nan() && q.is_nan());
        }
        self.strict_eq(x, y)
    }
    pub fn same_value_zero(&self, x: Value, y: Value) -> bool {
        self.strict_eq(x, y) || (x.is_num() && y.is_num() && x.as_num().is_nan() && y.as_num().is_nan())
    }
    pub fn loose_eq(&mut self, x: Value, y: Value) -> Res<bool> {
        let null = |v: Value| v.is_nullish() || (v.is_obj() && v.as_obj().has(MASQUERADES));
        if x.is_obj() == y.is_obj() && x.is_num() == y.is_num() && x.is_str() == y.is_str() && x.is_bool() == y.is_bool() && x.is_big() == y.is_big() && x.is_sym() == y.is_sym() {
            return Ok(self.strict_eq(x, y) || (null(x) && null(y)));
        }
        if x.is_nullish() || y.is_nullish() {
            return Ok(null(x) && null(y));
        }
        if x.is_bool() {
            return self.loose_eq(Value::int((x == TRUE) as i32), y);
        }
        if y.is_bool() {
            return self.loose_eq(x, Value::int((y == TRUE) as i32));
        }
        if x.is_obj() {
            let p = self.to_prim(x, Hint::Any)?;
            return self.loose_eq(p, y);
        }
        if y.is_obj() {
            let p = self.to_prim(y, Hint::Any)?;
            return self.loose_eq(x, p);
        }
        if x.is_sym() || y.is_sym() {
            return Ok(false);
        }
        if x.is_big() || y.is_big() {
            let (b, o) = if x.is_big() { (x, y) } else { (y, x) };
            if o.is_str() {
                return Ok(self.parse_big(o.as_str()).is_some_and(|n| n == b.as_big().n));
            }
            return Ok(b.as_big().n.cmp_f64(o.as_num()) == Some(Ordering::Equal));
        }
        Ok(self.to_num(x)? == self.to_num(y)?)
    }
    pub fn parse_big(&self, s: Gc<Str>) -> Option<BigInt> {
        let (a, b) = number::trimmed(s.chars(), true, true);
        if a >= b { Some(BigInt::default()) } else { BigInt::parse(&s.chars().slice(a, b).to_string()) }
    }
    /// How two values compare; none if they do not.
    pub fn compare(&mut self, x: Value, y: Value, left_first: bool) -> Res<Option<Ordering>> {
        if x.is_num() && y.is_num() {
            return Ok(x.as_num().partial_cmp(&y.as_num()));
        }
        if x.is_str() && y.is_str() {
            return Ok(Some(crate::builtins::array::units_cmp(x.as_str().chars(), y.as_str().chars())));
        }
        let (p, q) = if left_first {
            let p = self.to_prim(x, Hint::Number)?;
            (p, self.to_prim(y, Hint::Number)?)
        } else {
            let q = self.to_prim(y, Hint::Number)?;
            (self.to_prim(x, Hint::Number)?, q)
        };
        if p.is_str() && q.is_str() {
            return Ok(Some(crate::builtins::array::units_cmp(p.as_str().chars(), q.as_str().chars())));
        }
        if p.is_big() && q.is_str() {
            return Ok(self.parse_big(q.as_str()).map(|n| p.as_big().n.cmp(&n)));
        }
        if p.is_str() && q.is_big() {
            return Ok(self.parse_big(p.as_str()).map(|n| n.cmp(&q.as_big().n)));
        }
        let (p, q) = (self.to_numeric(p)?, self.to_numeric(q)?);
        Ok(match (p.is_big(), q.is_big()) {
            (true, true) => Some(p.as_big().n.cmp(&q.as_big().n)),
            (true, false) => p.as_big().n.cmp_f64(q.as_num()),
            (false, true) => q.as_big().n.cmp_f64(p.as_num()).map(Ordering::reverse),
            _ => p.as_num().partial_cmp(&q.as_num()),
        })
    }

    // Arithmetic, where the quick ways of the interpreter do not apply.

    pub fn add_values(&mut self, x: Value, y: Value) -> Res {
        if x.is_str() && y.is_str() {
            return self.concat(x.as_str(), y.as_str());
        }
        if x.is_num() && y.is_num() {
            return Ok(Value::num(x.as_num() + y.as_num()));
        }
        let p = self.to_prim(x, Hint::Any)?;
        let q = self.to_prim(y, Hint::Any)?;
        if p.is_str() || q.is_str() {
            let s = self.to_str(p)?;
            let t = self.to_str(q)?;
            return self.concat(s, t);
        }
        self.arith(BinOp::Add, p, q)
    }

    pub fn arith(&mut self, op: BinOp, x: Value, y: Value) -> Res {
        let x = self.to_numeric(x)?;
        let y = self.to_numeric(y)?;
        if x.is_big() || y.is_big() {
            if !x.is_big() || !y.is_big() {
                return self.type_err("Cannot mix BigInt and other types, use explicit conversions");
            }
            return self.big_arith(op, x, y);
        }
        let (p, q) = (x.as_num(), y.as_num());
        let int = number::to_int32;
        Ok(Value::num(match op {
            BinOp::Add => p + q,
            BinOp::Sub => p - q,
            BinOp::Mul => p * q,
            BinOp::Div => p / q,
            BinOp::Mod => modulo(p, q),
            BinOp::Exp => power(p, q),
            BinOp::BitAnd => (int(p) & int(q)) as f64,
            BinOp::BitOr => (int(p) | int(q)) as f64,
            BinOp::BitXor => (int(p) ^ int(q)) as f64,
            BinOp::Shl => int(p).wrapping_shl(int(q) as u32) as f64,
            BinOp::Shr => int(p).wrapping_shr(int(q) as u32) as f64,
            BinOp::UShr => (int(p) as u32).wrapping_shr(int(q) as u32) as f64,
            _ => f64::NAN,
        }))
    }
    fn big_arith(&mut self, op: BinOp, x: Value, y: Value) -> Res {
        let (p, q) = (x.as_big(), y.as_big());
        let (p, q) = (&p.n, &q.n);
        const MOST: usize = 1 << 25;
        let n = match op {
            BinOp::Add => p.add(q),
            BinOp::Sub => p.sub(q),
            BinOp::Mul => {
                if p.bits() + q.bits() > MOST {
                    return self.range_err("Maximum BigInt size exceeded");
                }
                p.mul(q)
            }
            BinOp::Div | BinOp::Mod => {
                if q.is_zero() {
                    return self.range_err("Division by zero");
                }
                let (d, r) = p.div_rem(q);
                if op == BinOp::Div { d } else { r }
            }
            BinOp::Exp => {
                if q.is_neg() {
                    return self.range_err("Exponent must be non-negative");
                }
                if p.bits() > 1 && (q.bits() > 32 || p.bits().saturating_mul(q.to_u64() as usize) > MOST) {
                    return self.range_err("Maximum BigInt size exceeded");
                }
                // Of 0, 1 and -1 only whether the exponent is odd matters.
                if p.bits() <= 1 && !q.is_zero() { p.pow(2 - (q.to_u64() & 1)) } else { p.pow(q.to_u64()) }
            }
            BinOp::BitAnd => p.bitwise(q, |a, b| a & b),
            BinOp::BitOr => p.bitwise(q, |a, b| a | b),
            BinOp::BitXor => p.bitwise(q, |a, b| a ^ b),
            BinOp::Shl | BinOp::Shr => {
                let left = (op == BinOp::Shl) != q.is_neg();
                let by = if q.bits() > 40 { usize::MAX } else { q.to_f64().abs() as usize };
                if left {
                    if by > MOST && !p.is_zero() {
                        return self.range_err("Maximum BigInt size exceeded");
                    }
                    if p.is_zero() { p.clone() } else { p.shl(by) }
                } else {
                    p.shr(by)
                }
            }
            _ => return self.type_err("BigInts have no unsigned right shift, use >> instead"),
        };
        Ok(self.big(n))
    }

    pub fn instance_of(&mut self, v: Value, f: Value) -> Res<bool> {
        if !f.is_obj() {
            return self.type_err("Right-hand side of 'instanceof' is not callable");
        }
        if let Some(h) = self.method(f, sym::HAS_INSTANCE)? {
            if h != self.realm.has_instance {
                let r = self.call(h, f, &[v])?;
                return Ok(self.truthy(r));
            }
        } else if !f.is_callable() {
            return self.type_err("Right-hand side of 'instanceof' is not callable");
        }
        self.has_instance(f, v)
    }
    /// `v instanceof f` for a function written in JavaScript of which the machine remembers that
    /// it has the usual `Symbol.hasInstance` and where its `prototype` is. None: ask `instance_of`.
    #[inline]
    pub fn instance_quick(&self, v: Value, f: Value) -> Option<bool> {
        let f = f.to_obj()?;
        if !matches!(f.data, Data::Func(_)) || f.has(EXOTIC) {
            return None;
        }
        let known = |k: Key| {
            let e = &self.found[(f.shape.0 as usize >> 4 ^ k.0 as usize) % crate::vm::FOUND];
            (e.shape == f.shape.0 && e.key == k && e.epoch == self.epoch).then_some((e.holder, e.slot as usize))
        };
        let (holder, slot) = known(sym::HAS_INSTANCE)?;
        if holder.is_null() || Gc(holder).slot(slot) != self.realm.has_instance {
            return None;
        }
        let (holder, slot) = known(a::PROTOTYPE)?;
        let p = if holder.is_null() { f.slot(slot) } else { return None }.to_obj()?;
        let Some(mut o) = v.to_obj() else { return Some(false) };
        loop {
            if o.has(EXOTIC) {
                return None;
            }
            match o.proto() {
                Some(q) if q == p => return Some(true),
                Some(q) => o = q,
                None => return Some(false),
            }
        }
    }
    pub fn has_instance(&mut self, f: Value, v: Value) -> Res<bool> {
        if !f.is_callable() {
            return Ok(false);
        }
        if let Some(b) = f.as_obj().bound() {
            return self.instance_of(v, Value::obj(b.target));
        }
        let Some(mut o) = v.to_obj() else { return Ok(false) };
        let p = self.get(f.as_obj(), a::PROTOTYPE)?;
        let Some(p) = p.to_obj() else { return self.type_err("Function has non-object prototype in instanceof check") };
        while let Some(q) = if o.has(EXOTIC) { self.get_proto(o)? } else { o.proto() } {
            if q == p {
                return Ok(true);
            }
            o = q;
        }
        Ok(false)
    }

    /// The constructor to make a similar object with.
    pub fn species(&mut self, o: Gc<Obj>, usual: Value) -> Res {
        let c = self.get(o, a::CONSTRUCTOR)?;
        if c.is_undef() {
            return Ok(usual);
        }
        let Some(c) = c.to_obj() else { return self.type_err("The .constructor property is not an object") };
        let s = self.get(c, sym::SPECIES)?;
        if s.is_nullish() {
            return Ok(usual);
        }
        if !s.is_ctor() {
            return self.type_err("object.constructor[Symbol.species] is not a constructor");
        }
        Ok(s)
    }
}

pub fn modulo(p: f64, q: f64) -> f64 {
    if q.is_infinite() && p.is_finite() {
        return p;
    }
    let r = p % q;
    if r == 0.0 && p.is_sign_negative() { -0.0 } else { r }
}
pub fn power(p: f64, q: f64) -> f64 {
    if q.is_nan() || (p.abs() == 1.0 && q.is_infinite()) { f64::NAN } else if q == 2.0 { p * p } else { p.powf(q) }
}
