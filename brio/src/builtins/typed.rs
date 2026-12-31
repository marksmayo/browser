//! ArrayBuffer, SharedArrayBuffer, typed arrays, DataView and Atomics.

use crate::atoms::*;
use crate::bigint::BigInt;
use crate::builtins::iterator::IterData;
use crate::heap::List;
use crate::number::to_int32;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;

pub struct BufferData {
    pub bytes: Vec<u8>,
    pub detached: bool,
    pub max: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    I8,
    U8,
    U8C,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F16,
    F32,
    F64,
}
use Kind::*;

pub const KINDS: [(Kind, &str, P); 12] = [
    (I8, "Int8Array", P::Int8Array),
    (U8, "Uint8Array", P::Uint8Array),
    (U8C, "Uint8ClampedArray", P::Uint8ClampedArray),
    (I16, "Int16Array", P::Int16Array),
    (U16, "Uint16Array", P::Uint16Array),
    (I32, "Int32Array", P::Int32Array),
    (U32, "Uint32Array", P::Uint32Array),
    (I64, "BigInt64Array", P::BigInt64Array),
    (U64, "BigUint64Array", P::BigUint64Array),
    (F16, "Float16Array", P::Float16Array),
    (F32, "Float32Array", P::Float32Array),
    (F64, "Float64Array", P::Float64Array),
];

impl Kind {
    #[inline]
    pub fn size(self) -> usize {
        match self {
            I8 | U8 | U8C => 1,
            I16 | U16 | F16 => 2,
            I32 | U32 | F32 => 4,
            _ => 8,
        }
    }
    pub fn is_big(self) -> bool {
        matches!(self, I64 | U64)
    }
}

/// A view of a buffer: a typed array or a DataView.
pub struct TypedData {
    pub buffer: Gc<Obj>,
    pub kind: Kind,
    pub offset: usize,
    /// How many elements, unless it goes with the length of the buffer.
    pub len: Option<usize>,
}

impl TypedData {
    /// How many elements there are now; nothing if it reaches out of the buffer.
    #[inline]
    pub fn count(&self) -> Option<usize> {
        let b = self.buffer.buffer()?;
        if b.detached {
            return None;
        }
        match self.len {
            Some(n) => (self.offset + n * self.kind.size() <= b.bytes.len()).then_some(n),
            None => b.bytes.len().checked_sub(self.offset).map(|n| n / self.kind.size()),
        }
    }
    pub fn bytes(&self) -> Option<&'static mut [u8]> {
        let n = self.count()?;
        Some(&mut self.buffer.buffer()?.bytes[self.offset..self.offset + n * self.kind.size()])
    }
}

pub fn half_to_f64(h: u16) -> f64 {
    let (s, e, m) = (if h >> 15 == 1 { -1.0 } else { 1.0 }, (h >> 10 & 31) as i32, (h & 1023) as f64);
    s * match e {
        0 => m * 2f64.powi(-24),
        31 if m == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + m / 1024.0) * 2f64.powi(e - 15),
    }
}
pub fn f64_to_half(x: f64) -> u16 {
    let s = if x.is_sign_negative() { 0x8000 } else { 0 };
    let a = x.abs();
    if a.is_nan() {
        return 0x7e00;
    }
    if a >= 65520.0 {
        return s | 0x7c00;
    }
    if a < 2f64.powi(-14) {
        return s | (a * 2f64.powi(24)).round_ties_even() as u16;
    }
    let e = ((a.to_bits() >> 52) as i32) - 1023;
    let m = (a / 2f64.powi(e) * 1024.0).round_ties_even() as i32 - 1024;
    s | ((((e + 15) << 10) + m) as u16)
}

impl Vm {
    fn load(&mut self, k: Kind, b: &[u8]) -> Value {
        macro_rules! n {
            ($t:ty) => {
                <$t>::from_le_bytes(b[..std::mem::size_of::<$t>()].try_into().unwrap())
            };
        }
        match k {
            I8 => Value::int(b[0] as i8 as i32),
            U8 | U8C => Value::int(b[0] as i32),
            I16 => Value::int(n!(i16) as i32),
            U16 => Value::int(n!(u16) as i32),
            I32 => Value::int(n!(i32)),
            U32 => Value::num(n!(u32) as f64),
            F16 => Value::num(half_to_f64(n!(u16))),
            F32 => Value::num(n!(f32) as f64),
            F64 => Value::num(n!(f64)),
            I64 => {
                let x = BigInt::from_i64(n!(i64));
                self.big(x)
            }
            U64 => {
                let x = BigInt::from_u64(n!(u64));
                self.big(x)
            }
        }
    }
    /// A value as it goes into an element: a number or a big integer.
    #[inline]
    fn for_kind(&mut self, k: Kind, v: Value) -> Res {
        if k.is_big() { self.to_big(v) } else if v.is_num() { Ok(v) } else { self.to_num(v).map(Value::num) }
    }
    #[inline]
    fn store(k: Kind, b: &mut [u8], v: Value) {
        macro_rules! p {
            ($x:expr) => {{
                let x = $x.to_le_bytes();
                b[..x.len()].copy_from_slice(&x)
            }};
        }
        if k.is_big() {
            return p!(v.as_big().n.to_u64());
        }
        let i = |v: Value| if v.is_int() { v.as_int() } else { to_int32(v.as_num()) };
        match k {
            I8 | U8 => b[0] = i(v) as u8,
            U8C => b[0] = if v.is_int() { v.as_int().clamp(0, 255) as u8 } else { v.as_num().clamp(0.0, 255.0).round_ties_even() as u8 },
            I16 | U16 => p!(i(v) as i16),
            I32 | U32 => p!(i(v)),
            F16 => p!(f64_to_half(v.as_num())),
            F32 => p!(v.as_num() as f32),
            _ => p!(v.as_num()),
        }
    }
    #[inline]
    pub fn typed_get(&mut self, o: Gc<Obj>, i: usize) -> Option<Value> {
        let t = o.typed()?;
        if o.class != Class::Typed || i >= t.count()? {
            return None;
        }
        let b = t.bytes()?;
        Some(self.load(t.kind, &b[i * t.kind.size()..]))
    }
    #[inline]
    pub fn typed_set(&mut self, o: Gc<Obj>, i: usize, v: Value) -> Res<()> {
        let t = o.typed().unwrap();
        let v = self.for_kind(t.kind, v)?;
        if let Some(b) = t.bytes() {
            let at = i.saturating_mul(t.kind.size());
            if at < b.len() {
                Vm::store(t.kind, &mut b[at..], v);
            }
        }
        Ok(())
    }
    /// Where an element is, if there is one. Answers what kind it is, too.
    #[inline(always)]
    fn element(o: Gc<Obj>, i: usize) -> Option<(Kind, *mut u8)> {
        let t = o.typed()?;
        let b = t.buffer.buffer()?;
        let (size, room) = (t.kind.size(), b.bytes.len());
        // A view that reaches out of its buffer has no elements at all.
        let fits = match t.len {
            Some(n) => i < n && t.offset + n * size <= room,
            None => t.offset + (i + 1) * size <= room,
        };
        (fits && !b.detached).then(|| (t.kind, unsafe { b.bytes.as_mut_ptr().add(t.offset + i * size) }))
    }
    /// An element of a typed array the quick way; nothing if there is none, or no quick way.
    #[inline(always)]
    pub fn quick_get(o: Gc<Obj>, i: u32) -> Option<Value> {
        let (k, p) = Vm::element(o, i as usize)?;
        // The place was checked, and need not be even.
        unsafe {
            Some(match k {
                U8 | U8C => Value::int(*p as i32),
                I8 => Value::int(*p as i8 as i32),
                I16 => Value::int((p as *const i16).read_unaligned() as i32),
                U16 => Value::int((p as *const u16).read_unaligned() as i32),
                I32 => Value::int((p as *const i32).read_unaligned()),
                U32 => Value::num((p as *const u32).read_unaligned() as f64),
                F32 => Value::num((p as *const f32).read_unaligned() as f64),
                F64 => Value::num((p as *const f64).read_unaligned()),
                F16 | I64 | U64 => return None,
            })
        }
    }
    /// The same for writing; answers whether it is done.
    #[inline(always)]
    pub fn quick_set(o: Gc<Obj>, i: u32, v: Value) -> bool {
        if !v.is_num() {
            return false;
        }
        let Some((k, p)) = Vm::element(o, i as usize) else { return false };
        let n = || if v.is_int() { v.as_int() } else { to_int32(v.as_num()) };
        unsafe {
            match k {
                U8 | I8 => *p = n() as u8,
                I16 | U16 => (p as *mut i16).write_unaligned(n() as i16),
                I32 | U32 => (p as *mut i32).write_unaligned(n()),
                F32 => (p as *mut f32).write_unaligned(v.as_num() as f32),
                F64 => (p as *mut f64).write_unaligned(v.as_num()),
                U8C if v.is_int() => *p = v.as_int().clamp(0, 255) as u8,
                U8C | F16 | I64 | U64 => return false,
            }
        }
        true
    }
    pub fn typed_len(&self, o: Gc<Obj>) -> Option<usize> {
        o.typed()?.count()
    }
    /// Can the number of elements change?
    pub fn typed_tracks(&self, o: Gc<Obj>) -> bool {
        o.typed().is_some_and(|t| t.len.is_none() || t.buffer.buffer().is_some_and(|b| b.max.is_some() && t.buffer.class == Class::ArrayBuffer))
    }

    pub fn new_buffer(&mut self, bytes: Vec<u8>) -> Gc<Obj> {
        self.core.heap.since += bytes.len();
        let p = self.realm.proto(P::ArrayBuffer);
        self.object_of(Class::ArrayBuffer, Some(p), Data::Buffer(Box::new(BufferData { bytes, detached: false, max: None })))
    }
    fn room_for(&mut self, n: f64) -> Res<usize> {
        if n > (1u64 << 32) as f64 { self.range_err("Array buffer allocation failed") } else { Ok(n as usize) }
    }
    pub fn new_typed(&mut self, kind: Kind, buffer: Gc<Obj>, offset: usize, len: Option<usize>) -> Gc<Obj> {
        let p = self.realm.proto(KINDS[kind as usize].2);
        let mut o = self.object_of(Class::Typed, Some(p), Data::Typed(Box::new(TypedData { buffer, kind, offset, len })));
        o.flags |= EXOTIC;
        o
    }
}

/// A typed array that can be used.
fn valid(vm: &mut Vm, v: Value) -> Res<(Gc<Obj>, &'static mut TypedData, usize)> {
    let Some(o) = v.to_obj().filter(|o| o.class == Class::Typed) else { return vm.type_err("this is not a typed array.") };
    let t = o.typed().unwrap();
    match t.count() {
        Some(n) => Ok((o, t, n)),
        None => vm.type_err("Cannot perform the operation on a detached or shrunken ArrayBuffer"),
    }
}
/// Make a typed array with a constructor, with room for so many elements.
fn make(vm: &mut Vm, c: Value, n: usize) -> Res<Gc<Obj>> {
    let v = vm.make(c, &[Value::num(n as f64)])?;
    let (o, _, len) = valid(vm, v)?;
    if len < n {
        return vm.type_err("The typed array made is too small");
    }
    Ok(o)
}
fn species(vm: &mut Vm, o: Gc<Obj>) -> Res {
    let k = o.typed().unwrap().kind;
    let usual = vm.realm.ctor(KINDS[k as usize].2);
    vm.species(o, usual)
}
fn like(vm: &mut Vm, o: Gc<Obj>, n: usize) -> Res<Gc<Obj>> {
    let c = species(vm, o)?;
    let r = make(vm, c, n)?;
    if r.typed().unwrap().kind.is_big() != o.typed().unwrap().kind.is_big() {
        return vm.type_err("Content type of the typed arrays differs");
    }
    Ok(r)
}
fn plain(vm: &mut Vm, k: Kind, n: usize) -> Res<Gc<Obj>> {
    let size = vm.room_for((n * k.size()) as f64)?;
    let b = vm.new_buffer(vec![0; size]);
    Ok(vm.new_typed(k, b, 0, Some(n)))
}

fn construct(vm: &mut Vm, args: Args, k: Kind) -> Res {
    let (_, name, p) = KINDS[k as usize];
    vm.need_new(name)?;
    let nt = vm.new_target;
    let first = args.get(0);
    let make = |vm: &mut Vm, buffer: Gc<Obj>, offset: usize, len: Option<usize>| -> Res {
        let mut o = vm.object_for(nt, p, Class::Typed, Data::Typed(Box::new(TypedData { buffer, kind: k, offset, len })))?;
        o.flags |= EXOTIC;
        Ok(Value::obj(o))
    };
    let Some(src) = first.to_obj() else {
        let n = vm.to_index(first)?;
        let size = vm.room_for(n as f64 * k.size() as f64)?;
        let b = vm.new_buffer(vec![0; size]);
        return make(vm, b, 0, Some(n));
    };
    if src.buffer().is_some() {
        let offset = vm.to_index(args.get(1))?;
        if offset % k.size() != 0 {
            return vm.range_err(&format!("start offset of {name} should be a multiple of {}", k.size()));
        }
        let len = if args.get(2).is_undef() { None } else { Some(vm.to_index(args.get(2))?) };
        let b = src.buffer().unwrap();
        if b.detached {
            return vm.type_err("Cannot perform Construct on a detached ArrayBuffer");
        }
        let size = b.bytes.len();
        let len = match len {
            Some(n) if offset + n * k.size() > size => return vm.range_err(&format!("Invalid typed array length: {n}")),
            Some(n) => Some(n),
            None if b.max.is_some() => {
                if offset > size {
                    return vm.range_err(&format!("Start offset {offset} is outside the bounds of the buffer"));
                }
                None
            }
            None => {
                if size % k.size() != 0 {
                    return vm.range_err(&format!("byte length of {name} should be a multiple of {}", k.size()));
                }
                if offset > size {
                    return vm.range_err(&format!("Start offset {offset} is outside the bounds of the buffer"));
                }
                Some((size - offset) / k.size())
            }
        };
        return make(vm, src, offset, len);
    }
    if src.class == Class::Typed {
        let (_, t, n) = valid(vm, first)?;
        if t.kind.is_big() != k.is_big() {
            return vm.type_err("Cannot mix BigInt and other types, use explicit conversions");
        }
        let b = vm.new_buffer(vec![0; n * k.size()]);
        let o = make(vm, b, 0, Some(n))?;
        if t.kind == k {
            b.buffer().unwrap().bytes.copy_from_slice(t.bytes().unwrap());
        } else {
            for i in 0..n {
                let v = vm.typed_get(src, i).unwrap_or(UNDEFINED);
                vm.typed_set(o.as_obj(), i, v)?;
            }
        }
        return Ok(o);
    }
    let list = gather(vm, first)?;
    let n = list.len();
    let size = vm.room_for(n as f64 * k.size() as f64)?;
    let b = vm.new_buffer(vec![0; size]);
    let o = make(vm, b, 0, Some(n))?;
    for i in 0..n {
        vm.typed_set(o.as_obj(), i, list[i])?;
    }
    Ok(o)
}
/// The values of something iterable, or like an array.
fn gather(vm: &mut Vm, v: Value) -> Res<List> {
    let mut l = List::new();
    if vm.method(v, sym::ITERATOR)?.is_some() {
        vm.iterate(v, |_, x| {
            l.push(x);
            Ok(())
        })?;
    } else {
        let o = vm.to_object(v)?;
        let n = vm.length_of(o)?;
        let n = vm.room_for(n)?;
        for i in 0..n {
            let x = vm.get(o, Key::index(i as u32))?;
            l.push(x);
        }
    }
    Ok(l)
}

fn each(vm: &mut Vm, this: Value, args: Args, back: bool, mut f: impl FnMut(&mut Vm, usize, Value, Value) -> Res<bool>) -> Res<()> {
    let (o, _, n) = valid(vm, this)?;
    if !args.get(0).is_callable() {
        return vm.not_callable(args.get(0)).map(|_| ());
    }
    for i in 0..n {
        let i = if back { n - 1 - i } else { i };
        let v = vm.typed_get(o, i).unwrap_or(UNDEFINED);
        let r = vm.call(args.get(0), args.get(1), &[v, Value::num(i as f64), this])?;
        if !f(vm, i, v, r)? {
            break;
        }
    }
    Ok(())
}
fn find(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res<(Value, Value)> {
    let mut out = (Value::int(-1), UNDEFINED);
    each(vm, this, args, back, |vm, i, v, r| {
        let y = vm.truthy(r);
        if y {
            out = (Value::num(i as f64), v);
        }
        Ok(!y)
    })?;
    Ok(out)
}
fn reduce(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let mut acc = if args.n > 1 { Some(args.get(1)) } else { None };
    let (o, _, n) = valid(vm, this)?;
    if !args.get(0).is_callable() {
        return vm.not_callable(args.get(0));
    }
    for i in 0..n {
        let i = if back { n - 1 - i } else { i };
        let v = vm.typed_get(o, i).unwrap_or(UNDEFINED);
        acc = Some(match acc {
            Some(x) => vm.call(args.get(0), UNDEFINED, &[x, v, Value::num(i as f64), this])?,
            None => v,
        });
    }
    match acc {
        Some(v) => Ok(v),
        None => vm.type_err("Reduce of empty array with no initial value"),
    }
}
fn sorted(vm: &mut Vm, o: Gc<Obj>, n: usize, f: Value) -> Res<List> {
    let mut l = List::new();
    for i in 0..n {
        let v = vm.typed_get(o, i).unwrap_or(UNDEFINED);
        l.push(v);
    }
    if f.is_undef() {
        l.sort_by(|x, y| if x.is_big() { x.as_big().n.cmp(&y.as_big().n) } else { order(x.as_num(), y.as_num()) });
        return Ok(l);
    }
    let v = std::mem::take(&mut *l);
    Ok(List::from(vm.sort_values(v, f)?))
}
/// Numbers in order, minus zero before zero and what is no number last.
fn order(x: f64, y: f64) -> std::cmp::Ordering {
    match (x.is_nan(), y.is_nan()) {
        (false, false) => x.total_cmp(&y),
        (a, b) => a.cmp(&b),
    }
}

fn base64_out(b: &[u8], url: bool, pad: bool) -> String {
    let t: &[u8; 64] = if url { b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_" } else { b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/" };
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(t[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else if pad {
                s.push('=');
            }
        }
    }
    s
}
fn base64_in(s: &str, url: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut n, mut bits, mut pad, mut count) = (0u32, 0, 0, 0);
    for c in s.bytes() {
        let v = match c {
            b' ' | b'\t' | b'\n' | 12 | b'\r' => continue,
            b'=' => {
                pad += 1;
                continue;
            }
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' if !url => 62,
            b'/' if !url => 63,
            b'-' if url => 62,
            b'_' if url => 63,
            _ => return None,
        };
        if pad > 0 {
            return None;
        }
        count += 1;
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    (count % 4 != 1 && (pad == 0 || (count + pad) % 4 == 0)).then_some(out)
}

pub fn setup(vm: &mut Vm) {
    let mut r = vm.realm;
    let global = r.global;

    // Buffers.
    fn buffer(vm: &mut Vm, args: Args, p: P, class: Class, name: &str) -> Res {
        vm.need_new(name)?;
        let n = vm.to_index(args.get(0))?;
        let mut max = None;
        if let Some(o) = args.get(1).to_obj() {
            let v = vm.get(o, a::MAX_BYTE_LENGTH)?;
            if !v.is_undef() {
                let m = vm.to_index(v)?;
                if n > m {
                    return vm.range_err("Invalid array buffer max length");
                }
                max = Some(m);
            }
        }
        let mut o = vm.object_for(vm.new_target, p, class, Data::None)?;
        let n = vm.room_for(n.max(max.unwrap_or(0)) as f64).map(|_| n)?;
        vm.core.heap.since += n;
        o.data = Data::Buffer(Box::new(BufferData { bytes: vec![0; n], detached: false, max }));
        Ok(Value::obj(o))
    }
    fn this_buffer(vm: &mut Vm, v: Value, class: Class) -> Res<(Gc<Obj>, &'static mut BufferData)> {
        match v.to_obj().filter(|o| o.class == class).and_then(|o| Some((o, o.buffer()?))) {
            Some(x) => Ok(x),
            None => vm.incompatible(if class == Class::ArrayBuffer { "ArrayBuffer.prototype method" } else { "SharedArrayBuffer.prototype method" }, v),
        }
    }
    fn slice(vm: &mut Vm, this: Value, args: Args, class: Class, p: P) -> Res {
        let (o, b) = this_buffer(vm, this, class)?;
        if b.detached {
            return vm.type_err("Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer");
        }
        let n = b.bytes.len() as f64;
        let from = vm.to_pos(args.get(0), n, 0.0)?;
        let to = vm.to_pos(args.get(1), n, n)?.max(from);
        let len = (to - from) as usize;
        let usual = vm.realm.ctor(p);
        let c = vm.species(o, usual)?;
        let v = vm.make(c, &[Value::num(len as f64)])?;
        let (new, nb) = this_buffer(vm, v, class)?;
        if new == o || nb.detached || nb.bytes.len() < len {
            return vm.type_err("Species constructor did not give a suitable ArrayBuffer");
        }
        if b.detached {
            return vm.type_err("Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer");
        }
        let end = (from as usize + len).min(b.bytes.len());
        if (from as usize) < end {
            nb.bytes[..end - from as usize].copy_from_slice(&b.bytes[from as usize..end]);
        }
        Ok(v)
    }
    const AB: Class = Class::ArrayBuffer;
    const SAB: Class = Class::SharedArrayBuffer;
    let p = vm.proto_object(P::ArrayBuffer, P::Object);
    let c = vm.constructor(P::ArrayBuffer, "ArrayBuffer", 1, |vm, _, args| buffer(vm, args, P::ArrayBuffer, AB, "ArrayBuffer"));
    vm.species_on(c);
    vm.method_on(c, "isView", 1, |_, _, args| Ok(Value::bool(args.get(0).to_obj().is_some_and(|o| o.typed().is_some()))));
    fn transfer(vm: &mut Vm, this: Value, args: Args, keep: bool) -> Res {
        let (_, b) = this_buffer(vm, this, AB)?;
        let n = if args.get(0).is_undef() { b.bytes.len() } else { vm.to_index(args.get(0))? };
        if b.detached {
            return vm.type_err("Cannot transfer a detached ArrayBuffer");
        }
        let n = vm.room_for(n as f64)?;
        let mut bytes = std::mem::take(&mut b.bytes);
        bytes.resize(n, 0);
        b.detached = true;
        let o = vm.new_buffer(bytes);
        if keep {
            o.buffer().unwrap().max = b.max;
        }
        Ok(Value::obj(o))
    }
    vm.methods_on(
        p,
        &[
            ("slice", 2, |vm, this, args| slice(vm, this, args, AB, P::ArrayBuffer)),
            ("resize", 1, |vm, this, args| {
                let (_, b) = this_buffer(vm, this, AB)?;
                let Some(max) = b.max else { return vm.incompatible("ArrayBuffer.prototype.resize", this) };
                let n = vm.to_index(args.get(0))?;
                if b.detached {
                    return vm.type_err("Cannot resize a detached ArrayBuffer");
                }
                if n > max {
                    return vm.range_err("ArrayBuffer.prototype.resize: Invalid length parameter");
                }
                b.bytes.resize(n, 0);
                Ok(UNDEFINED)
            }),
            ("transfer", 0, |vm, this, args| transfer(vm, this, args, true)),
            ("transferToFixedLength", 0, |vm, this, args| transfer(vm, this, args, false)),
        ],
    );
    vm.getters_on(
        p,
        &[
            ("byteLength", |vm, this, _| Ok(Value::num(this_buffer(vm, this, AB)?.1.bytes.len() as f64))),
            ("maxByteLength", |vm, this, _| {
                let b = this_buffer(vm, this, AB)?.1;
                Ok(Value::num(if b.detached { 0 } else { b.max.unwrap_or(b.bytes.len()) } as f64))
            }),
            ("resizable", |vm, this, _| Ok(Value::bool(this_buffer(vm, this, AB)?.1.max.is_some()))),
            ("detached", |vm, this, _| Ok(Value::bool(this_buffer(vm, this, AB)?.1.detached))),
        ],
    );
    vm.tag(p, "ArrayBuffer");
    let p = vm.proto_object(P::SharedArrayBuffer, P::Object);
    let c = vm.constructor(P::SharedArrayBuffer, "SharedArrayBuffer", 1, |vm, _, args| buffer(vm, args, P::SharedArrayBuffer, SAB, "SharedArrayBuffer"));
    vm.species_on(c);
    vm.methods_on(
        p,
        &[
            ("slice", 2, |vm, this, args| slice(vm, this, args, SAB, P::SharedArrayBuffer)),
            ("grow", 1, |vm, this, args| {
                let (_, b) = this_buffer(vm, this, SAB)?;
                let Some(max) = b.max else { return vm.incompatible("SharedArrayBuffer.prototype.grow", this) };
                let n = vm.to_index(args.get(0))?;
                if n > max || n < b.bytes.len() {
                    return vm.range_err("SharedArrayBuffer.prototype.grow: Invalid length parameter");
                }
                b.bytes.resize(n, 0);
                Ok(UNDEFINED)
            }),
        ],
    );
    vm.getters_on(
        p,
        &[
            ("byteLength", |vm, this, _| Ok(Value::num(this_buffer(vm, this, SAB)?.1.bytes.len() as f64))),
            ("maxByteLength", |vm, this, _| {
                let b = this_buffer(vm, this, SAB)?.1;
                Ok(Value::num(b.max.unwrap_or(b.bytes.len()) as f64))
            }),
            ("growable", |vm, this, _| Ok(Value::bool(this_buffer(vm, this, SAB)?.1.max.is_some()))),
        ],
    );
    vm.tag(p, "SharedArrayBuffer");

    // What all typed arrays share.
    let tp = vm.proto_object(P::TypedArray, P::Object);
    let n = vm.str("TypedArray");
    let tc = vm.native_with(n, 0, |vm, _, _| vm.type_err("Abstract class TypedArray not directly constructable"), None, true);
    vm.put(tc, a::PROTOTYPE, Value::obj(tp), 0);
    vm.put(tp, a::CONSTRUCTOR, Value::obj(tc), HIDDEN);
    r.ctors[P::TypedArray as usize] = Value::obj(tc);
    vm.species_on(tc);
    vm.methods_on(
        tc,
        &[
            ("from", 1, |vm, this, args| {
                if !this.is_ctor() {
                    let s = vm.show(this);
                    return vm.type_err(&format!("{s} is not a constructor"));
                }
                let f = args.get(1);
                if !f.is_undef() && !f.is_callable() {
                    return vm.not_callable(f);
                }
                let l = gather(vm, args.get(0))?;
                let o = make(vm, this, l.len())?;
                for i in 0..l.len() {
                    let v = if f.is_undef() { l[i] } else { vm.call(f, args.get(2), &[l[i], Value::num(i as f64)])? };
                    vm.set_or_throw(o, Key::index(i as u32), v)?;
                }
                Ok(Value::obj(o))
            }),
            ("of", 0, |vm, this, args| {
                if !this.is_ctor() {
                    let s = vm.show(this);
                    return vm.type_err(&format!("{s} is not a constructor"));
                }
                let o = make(vm, this, args.n)?;
                for (i, &v) in args.all().iter().enumerate() {
                    vm.set_or_throw(o, Key::index(i as u32), v)?;
                }
                Ok(Value::obj(o))
            }),
        ],
    );
    fn this_typed(vm: &mut Vm, v: Value) -> Res<&'static mut TypedData> {
        match v.to_obj().filter(|o| o.class == Class::Typed).and_then(|o| o.typed()) {
            Some(t) => Ok(t),
            None => vm.incompatible("TypedArray.prototype getter", v),
        }
    }
    vm.getters_on(
        tp,
        &[
            ("buffer", |vm, this, _| Ok(Value::obj(this_typed(vm, this)?.buffer))),
            ("byteLength", |vm, this, _| {
                let t = this_typed(vm, this)?;
                Ok(Value::num((t.count().unwrap_or(0) * t.kind.size()) as f64))
            }),
            ("byteOffset", |vm, this, _| {
                let t = this_typed(vm, this)?;
                Ok(Value::num(if t.count().is_some() { t.offset } else { 0 } as f64))
            }),
            ("length", |vm, this, _| Ok(Value::num(this_typed(vm, this)?.count().unwrap_or(0) as f64))),
        ],
    );
    vm.getter_on(tp, sym::TO_STRING_TAG, |vm, this, _| match this.to_obj().filter(|o| o.class == Class::Typed).and_then(|o| o.typed()) {
        Some(t) => Ok(vm.str(KINDS[t.kind as usize].1)),
        None => Ok(UNDEFINED),
    });
    vm.methods_on(
        tp,
        &[
            ("at", 1, |vm, this, args| {
                let (o, _, n) = valid(vm, this)?;
                let i = vm.to_int(args.get(0))?;
                let i = if i < 0.0 { i + n as f64 } else { i };
                Ok(if i < 0.0 { UNDEFINED } else { vm.typed_get(o, i as usize).unwrap_or(UNDEFINED) })
            }),
            ("copyWithin", 2, |vm, this, args| {
                let (_, t, n) = valid(vm, this)?;
                let to = vm.to_pos(args.get(0), n as f64, 0.0)? as usize;
                let from = vm.to_pos(args.get(1), n as f64, 0.0)? as usize;
                let end = vm.to_pos(args.get(2), n as f64, n as f64)? as usize;
                let (_, _, now) = valid(vm, this)?;
                let end = end.min(now);
                if end > from && to < now {
                    let count = (end - from).min(now - to);
                    let s = t.kind.size();
                    t.bytes().unwrap().copy_within(from * s..(from + count) * s, to * s);
                }
                Ok(this)
            }),
            ("every", 1, |vm, this, args| {
                let mut ok = true;
                each(vm, this, args, false, |vm, _, _, r| {
                    ok = vm.truthy(r);
                    Ok(ok)
                })?;
                Ok(Value::bool(ok))
            }),
            ("fill", 1, |vm, this, args| {
                let (_, t, n) = valid(vm, this)?;
                let v = vm.for_kind(t.kind, args.get(0))?;
                let from = vm.to_pos(args.get(1), n as f64, 0.0)? as usize;
                let to = vm.to_pos(args.get(2), n as f64, n as f64)? as usize;
                let (_, _, now) = valid(vm, this)?;
                let s = t.kind.size();
                let b = t.bytes().unwrap();
                for i in from..to.min(now) {
                    Vm::store(t.kind, &mut b[i * s..], v);
                }
                Ok(this)
            }),
            ("filter", 1, |vm, this, args| {
                let mut l = List::new();
                each(vm, this, args, false, |vm, _, v, r| {
                    if vm.truthy(r) {
                        l.push(v);
                    }
                    Ok(true)
                })?;
                let o = like(vm, this.as_obj(), l.len())?;
                for i in 0..l.len() {
                    vm.typed_set(o, i, l[i])?;
                }
                Ok(Value::obj(o))
            }),
            ("find", 1, |vm, this, args| find(vm, this, args, false).map(|x| x.1)),
            ("findIndex", 1, |vm, this, args| find(vm, this, args, false).map(|x| x.0)),
            ("findLast", 1, |vm, this, args| find(vm, this, args, true).map(|x| x.1)),
            ("findLastIndex", 1, |vm, this, args| find(vm, this, args, true).map(|x| x.0)),
            ("forEach", 1, |vm, this, args| each(vm, this, args, false, |_, _, _, _| Ok(true)).map(|_| UNDEFINED)),
            ("includes", 1, |vm, this, args| {
                let (o, _, n) = valid(vm, this)?;
                let from = if n == 0 { 0 } else { vm.to_pos(args.get(1), n as f64, 0.0)? as usize };
                for i in from..n {
                    let v = vm.typed_get(o, i).unwrap_or(UNDEFINED);
                    if vm.same_value_zero(v, args.get(0)) {
                        return Ok(TRUE);
                    }
                }
                Ok(FALSE)
            }),
            ("indexOf", 1, |vm, this, args| {
                let (o, _, n) = valid(vm, this)?;
                let from = if n == 0 { 0 } else { vm.to_pos(args.get(1), n as f64, 0.0)? as usize };
                for i in from..n {
                    if let Some(v) = vm.typed_get(o, i) {
                        if vm.strict_eq(v, args.get(0)) {
                            return Ok(Value::num(i as f64));
                        }
                    }
                }
                Ok(Value::int(-1))
            }),
            ("join", 1, |vm, this, args| {
                let (o, _, _) = valid(vm, this)?;
                vm.join(o, args.get(0), false)
            }),
            ("lastIndexOf", 1, |vm, this, args| {
                let (o, _, n) = valid(vm, this)?;
                if n == 0 {
                    return Ok(Value::int(-1));
                }
                let from = if args.n > 1 { vm.to_int(args.get(1))? } else { n as f64 - 1.0 };
                let from = if from < 0.0 { n as f64 + from } else { from.min(n as f64 - 1.0) };
                let mut i = from;
                while i >= 0.0 {
                    if let Some(v) = vm.typed_get(o, i as usize) {
                        if vm.strict_eq(v, args.get(0)) {
                            return Ok(Value::num(i));
                        }
                    }
                    i -= 1.0;
                }
                Ok(Value::int(-1))
            }),
            ("map", 1, |vm, this, args| {
                let (o, _, n) = valid(vm, this)?;
                if !args.get(0).is_callable() {
                    return vm.not_callable(args.get(0));
                }
                let out = like(vm, o, n)?;
                each(vm, this, args, false, |vm, i, _, r| vm.typed_set(out, i, r).map(|_| true))?;
                Ok(Value::obj(out))
            }),
            ("reduce", 1, |vm, this, args| reduce(vm, this, args, false)),
            ("reduceRight", 1, |vm, this, args| reduce(vm, this, args, true)),
            ("reverse", 0, |vm, this, _| {
                let (_, t, n) = valid(vm, this)?;
                let (s, b) = (t.kind.size(), t.bytes().unwrap());
                for i in 0..n / 2 {
                    for k in 0..s {
                        b.swap(i * s + k, (n - 1 - i) * s + k);
                    }
                }
                Ok(this)
            }),
            ("set", 1, |vm, this, args| {
                let t = this_typed(vm, this)?;
                let at = vm.to_int(args.get(1))?;
                if at < 0.0 {
                    return vm.range_err("offset is out of bounds");
                }
                let (o, _, n) = valid(vm, this)?;
                if let Some(s) = args.get(0).to_obj().filter(|o| o.class == Class::Typed) {
                    let (_, u, m) = valid(vm, args.get(0))?;
                    if u.kind.is_big() != t.kind.is_big() {
                        return vm.type_err("Cannot mix BigInt and other types, use explicit conversions");
                    }
                    if m as f64 + at > n as f64 {
                        return vm.range_err("offset is out of bounds");
                    }
                    let at = at as usize;
                    if u.kind == t.kind {
                        let b = u.bytes().unwrap().to_vec();
                        t.bytes().unwrap()[at * t.kind.size()..][..b.len()].copy_from_slice(&b);
                    } else {
                        let mut l = List::new();
                        for i in 0..m {
                            let v = vm.typed_get(s, i).unwrap_or(UNDEFINED);
                            l.push(v);
                        }
                        for i in 0..m {
                            vm.typed_set(o, at + i, l[i])?;
                        }
                    }
                    return Ok(UNDEFINED);
                }
                let s = vm.to_object(args.get(0))?;
                let m = vm.length_of(s)?;
                if m + at > n as f64 {
                    return vm.range_err("offset is out of bounds");
                }
                for i in 0..m as usize {
                    let v = vm.get(s, Key::index(i as u32))?;
                    vm.typed_set(o, at as usize + i, v)?;
                }
                Ok(UNDEFINED)
            }),
            ("slice", 2, |vm, this, args| {
                let (o, t, n) = valid(vm, this)?;
                let from = vm.to_pos(args.get(0), n as f64, 0.0)? as usize;
                let to = vm.to_pos(args.get(1), n as f64, n as f64)? as usize;
                let count = to.saturating_sub(from);
                let out = like(vm, o, count)?;
                if count > 0 {
                    let (_, _, now) = valid(vm, this)?;
                    let to = to.min(now);
                    let u = out.typed().unwrap();
                    if u.kind == t.kind {
                        let s = t.kind.size();
                        if from < to {
                            let b = t.bytes().unwrap()[from * s..to * s].to_vec();
                            u.bytes().unwrap()[..b.len()].copy_from_slice(&b);
                        }
                    } else {
                        for i in from..to {
                            let v = vm.typed_get(o, i).unwrap_or(UNDEFINED);
                            vm.typed_set(out, i - from, v)?;
                        }
                    }
                }
                Ok(Value::obj(out))
            }),
            ("some", 1, |vm, this, args| {
                let mut any = false;
                each(vm, this, args, false, |vm, _, _, r| {
                    any = vm.truthy(r);
                    Ok(!any)
                })?;
                Ok(Value::bool(any))
            }),
            ("sort", 1, |vm, this, args| {
                let f = args.get(0);
                if !f.is_undef() && !f.is_callable() {
                    return vm.type_err("The comparison function must be either a function or undefined");
                }
                let (o, _, n) = valid(vm, this)?;
                let l = sorted(vm, o, n, f)?;
                for i in 0..n {
                    vm.typed_set(o, i, l[i])?;
                }
                Ok(this)
            }),
            ("subarray", 2, |vm, this, args| {
                let t = this_typed(vm, this)?;
                let n = t.count().unwrap_or(0) as f64;
                let from = vm.to_pos(args.get(0), n, 0.0)?;
                let c;
                let at = Value::num((t.offset + from as usize * t.kind.size()) as f64);
                let b = Value::obj(t.buffer);
                let v = if t.len.is_none() && args.get(1).is_undef() {
                    c = species(vm, this.as_obj())?;
                    vm.make(c, &[b, at])?
                } else {
                    let to = vm.to_pos(args.get(1), n, n)?;
                    c = species(vm, this.as_obj())?;
                    vm.make(c, &[b, at, Value::num((to - from).max(0.0))])?
                };
                let (_, u, _) = valid(vm, v)?;
                if u.kind.is_big() != t.kind.is_big() {
                    return vm.type_err("Content type of the typed arrays differs");
                }
                Ok(v)
            }),
            ("toLocaleString", 0, |vm, this, _| {
                let (o, _, _) = valid(vm, this)?;
                vm.join(o, UNDEFINED, true)
            }),
            ("toReversed", 0, |vm, this, _| {
                let (o, t, n) = valid(vm, this)?;
                let out = plain(vm, t.kind, n)?;
                for i in 0..n {
                    let v = vm.typed_get(o, n - 1 - i).unwrap_or(UNDEFINED);
                    vm.typed_set(out, i, v)?;
                }
                Ok(Value::obj(out))
            }),
            ("toSorted", 1, |vm, this, args| {
                let f = args.get(0);
                if !f.is_undef() && !f.is_callable() {
                    return vm.type_err("The comparison function must be either a function or undefined");
                }
                let (o, t, n) = valid(vm, this)?;
                let out = plain(vm, t.kind, n)?;
                let l = sorted(vm, o, n, f)?;
                for i in 0..n {
                    vm.typed_set(out, i, l[i])?;
                }
                Ok(Value::obj(out))
            }),
            ("with", 2, |vm, this, args| {
                let (o, t, n) = valid(vm, this)?;
                let i = vm.to_int(args.get(0))?;
                let i = if i < 0.0 { i + n as f64 } else { i };
                let x = vm.for_kind(t.kind, args.get(1))?;
                if i < 0.0 || i >= t.count().unwrap_or(0) as f64 {
                    return vm.range_err("Invalid typed array index");
                }
                let out = plain(vm, t.kind, n)?;
                for k in 0..n {
                    let v = if k == i as usize { x } else { vm.typed_get(o, k).unwrap_or(if t.kind.is_big() { x } else { UNDEFINED }) };
                    vm.typed_set(out, k, v)?;
                }
                Ok(Value::obj(out))
            }),
        ],
    );
    fn iter(vm: &mut Vm, this: Value, kind: u8) -> Res {
        valid(vm, this)?;
        Ok(vm.iter_object(P::ArrayIterator, IterData::Array(this, 0.0, kind)))
    }
    vm.method_on(tp, "keys", 0, |vm, this, _| iter(vm, this, 0));
    vm.method_on(tp, "entries", 0, |vm, this, _| iter(vm, this, 2));
    let v = vm.method_on(tp, "values", 0, |vm, this, _| iter(vm, this, 1));
    vm.put(tp, sym::ITERATOR, v, HIDDEN);
    // The same function as that of arrays.
    let ap = r.proto(P::Array);
    if let Ok(f) = vm.get(ap, a::TO_STRING) {
        vm.put(tp, a::TO_STRING, f, HIDDEN);
    }

    macro_rules! kinds {
        ($($k:ident)*) => {$(
            let (kind, name, p) = KINDS[$k as usize];
            let proto = vm.proto_object(p, P::TypedArray);
            let c = vm.constructor(p, name, 3, |vm, _, args| construct(vm, args, $k));
            let _ = vm.set_proto(c, Some(tc));
            for o in [proto, c] {
                vm.put_name(o, "BYTES_PER_ELEMENT", Value::int(kind.size() as i32), 0);
            }
        )*};
    }
    kinds!(I8 U8 U8C I16 U16 I32 U32 I64 U64 F16 F32 F64);
    let up = r.proto(P::Uint8Array);
    let uc = r.ctor(P::Uint8Array).as_obj();
    fn bytes_of(vm: &mut Vm, this: Value) -> Res<&'static mut [u8]> {
        let t = this_typed(vm, this)?;
        if t.kind != U8 {
            return vm.incompatible("Uint8Array.prototype method", this);
        }
        Ok(valid(vm, this)?.1.bytes().unwrap())
    }
    fn url(vm: &mut Vm, o: Value) -> Res<bool> {
        let Some(o) = o.to_obj() else { return Ok(false) };
        let v = vm.get_name(o, "alphabet")?;
        if v.is_undef() {
            return Ok(false);
        }
        match &(if v.is_str() { v.as_str().to_string() } else { String::new() })[..] {
            "base64" => Ok(false),
            "base64url" => Ok(true),
            _ => vm.type_err("expected alphabet to be either \"base64\" or \"base64url\""),
        }
    }
    fn hex(s: &str) -> Option<Vec<u8>> {
        if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some((0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect())
    }
    fn text(vm: &mut Vm, v: Value) -> Res<String> {
        if v.is_str() { Ok(v.as_str().to_string()) } else { vm.type_err("expected input to be a string") }
    }
    fn from_bytes(vm: &mut Vm, b: Option<Vec<u8>>) -> Res {
        let Some(b) = b else { return vm.syntax_err("The input is not correctly encoded") };
        let n = b.len();
        let b = vm.new_buffer(b);
        Ok(Value::obj(vm.new_typed(U8, b, 0, Some(n))))
    }
    vm.methods_on(
        up,
        &[
            ("toHex", 0, |vm, this, _| {
                let s: String = bytes_of(vm, this)?.iter().map(|b| format!("{b:02x}")).collect();
                Ok(vm.str(&s))
            }),
            ("toBase64", 0, |vm, this, args| {
                bytes_of(vm, this)?;
                let u = url(vm, args.get(0))?;
                let pad = match args.get(0).to_obj() {
                    Some(o) => {
                        let v = vm.get_name(o, "omitPadding")?;
                        !vm.truthy(v)
                    }
                    None => true,
                };
                let s = base64_out(bytes_of(vm, this)?, u, pad);
                Ok(vm.str(&s))
            }),
        ],
    );
    vm.methods_on(
        uc,
        &[
            ("fromHex", 1, |vm, _, args| {
                let s = text(vm, args.get(0))?;
                from_bytes(vm, hex(&s))
            }),
            ("fromBase64", 1, |vm, _, args| {
                let s = text(vm, args.get(0))?;
                let u = url(vm, args.get(1))?;
                from_bytes(vm, base64_in(&s, u))
            }),
        ],
    );

    // DataView.
    let dp = vm.proto_object(P::DataView, P::Object);
    vm.constructor(P::DataView, "DataView", 1, |vm, _, args| {
        vm.need_new("DataView")?;
        let Some(b) = args.get(0).to_obj().filter(|o| o.buffer().is_some()) else { return vm.type_err("First argument to DataView constructor must be an ArrayBuffer") };
        let offset = vm.to_index(args.get(1))?;
        let d = b.buffer().unwrap();
        if d.detached {
            return vm.type_err("Cannot perform DataView on a detached ArrayBuffer");
        }
        if offset > d.bytes.len() {
            return vm.range_err(&format!("Start offset {offset} is outside the bounds of the buffer"));
        }
        let len = if !args.get(2).is_undef() {
            let n = vm.to_index(args.get(2))?;
            if offset + n > d.bytes.len() {
                return vm.range_err(&format!("Invalid DataView length {n}"));
            }
            Some(n)
        } else if d.max.is_some() {
            None
        } else {
            Some(d.bytes.len() - offset)
        };
        let o = vm.object_for(vm.new_target, P::DataView, Class::DataView, Data::Typed(Box::new(TypedData { buffer: b, kind: U8, offset, len })))?;
        if d.detached {
            return vm.type_err("Cannot perform DataView on a detached ArrayBuffer");
        }
        if offset + len.unwrap_or(0) > d.bytes.len() {
            return vm.range_err("Invalid DataView length");
        }
        Ok(Value::obj(o))
    });
    fn view(vm: &mut Vm, v: Value) -> Res<&'static mut TypedData> {
        match v.to_obj().filter(|o| o.class == Class::DataView).and_then(|o| o.typed()) {
            Some(t) => Ok(t),
            None => vm.incompatible("DataView.prototype method", v),
        }
    }
    fn view_bytes(vm: &mut Vm, t: &TypedData) -> Res<&'static mut [u8]> {
        match t.bytes() {
            Some(b) => Ok(b),
            None => vm.type_err("Cannot perform DataView method on a detached or shrunken ArrayBuffer"),
        }
    }
    vm.getters_on(
        dp,
        &[
            ("buffer", |vm, this, _| Ok(Value::obj(view(vm, this)?.buffer))),
            ("byteLength", |vm, this, _| {
                let t = view(vm, this)?;
                Ok(Value::num(view_bytes(vm, t)?.len() as f64))
            }),
            ("byteOffset", |vm, this, _| {
                let t = view(vm, this)?;
                view_bytes(vm, t)?;
                Ok(Value::num(t.offset as f64))
            }),
        ],
    );
    vm.tag(dp, "DataView");
    fn view_get(vm: &mut Vm, this: Value, args: Args, k: Kind) -> Res {
        let t = view(vm, this)?;
        let i = vm.to_index(args.get(0))?;
        let little = vm.truthy(args.get(1));
        let b = view_bytes(vm, t)?;
        let n = k.size();
        if i.saturating_add(n) > b.len() {
            return vm.range_err("Offset is outside the bounds of the DataView");
        }
        let mut x = [0u8; 8];
        x[..n].copy_from_slice(&b[i..i + n]);
        if !little {
            x[..n].reverse();
        }
        Ok(vm.load(k, &x))
    }
    fn view_set(vm: &mut Vm, this: Value, args: Args, k: Kind) -> Res {
        let t = view(vm, this)?;
        let i = vm.to_index(args.get(0))?;
        let v = vm.for_kind(k, args.get(1))?;
        let little = vm.truthy(args.get(2));
        let b = view_bytes(vm, t)?;
        let n = k.size();
        if i.saturating_add(n) > b.len() {
            return vm.range_err("Offset is outside the bounds of the DataView");
        }
        let mut x = [0u8; 8];
        Vm::store(k, &mut x, v);
        if !little {
            x[..n].reverse();
        }
        b[i..i + n].copy_from_slice(&x[..n]);
        Ok(UNDEFINED)
    }
    macro_rules! views {
        ($($get:literal $set:literal $k:ident)*) => {
            vm.methods_on(dp, &[$(
                ($get, 1, |vm, this, args| view_get(vm, this, args, $k)),
                ($set, 2, |vm, this, args| view_set(vm, this, args, $k)),
            )*])
        };
    }
    views!("getInt8" "setInt8" I8 "getUint8" "setUint8" U8 "getInt16" "setInt16" I16 "getUint16" "setUint16" U16 "getInt32" "setInt32" I32 "getUint32" "setUint32" U32
        "getBigInt64" "setBigInt64" I64 "getBigUint64" "setBigUint64" U64 "getFloat16" "setFloat16" F16 "getFloat32" "setFloat32" F32 "getFloat64" "setFloat64" F64);

    // Atomics: with one thread, everything is.
    fn place(vm: &mut Vm, args: Args, wait: bool) -> Res<(Gc<Obj>, &'static mut TypedData, usize)> {
        let (o, t, n) = valid(vm, args.get(0))?;
        if if wait { !matches!(t.kind, I32 | I64) } else { matches!(t.kind, U8C | F16 | F32 | F64) } {
            return vm.type_err("Invalid integer typed array");
        }
        let i = vm.to_index(args.get(1))?;
        if i >= n {
            return vm.range_err("Invalid atomic access index");
        }
        Ok((o, t, i))
    }
    /// Is the element still there, after scripts ran to convert the other arguments?
    fn again(vm: &mut Vm, args: Args, i: usize) -> Res<()> {
        let (_, _, n) = valid(vm, args.get(0))?;
        if i >= n { vm.range_err("Invalid atomic access index") } else { Ok(()) }
    }
    fn change(vm: &mut Vm, args: Args, f: fn(u64, u64) -> u64) -> Res {
        let (o, t, i) = place(vm, args, false)?;
        let v = if t.kind.is_big() { vm.to_big(args.get(2))? } else { Value::num(vm.to_int(args.get(2))?) };
        again(vm, args, i)?;
        let old = vm.typed_get(o, i).unwrap_or(UNDEFINED);
        let s = t.kind.size();
        let b = &mut t.bytes().unwrap()[i * s..i * s + s];
        let (mut x, mut y) = ([0u8; 8], [0u8; 8]);
        x[..s].copy_from_slice(b);
        Vm::store(t.kind, &mut y, v);
        b.copy_from_slice(&f(u64::from_le_bytes(x), u64::from_le_bytes(y)).to_le_bytes()[..s]);
        Ok(old)
    }
    let at = vm.object();
    vm.put_name(global, "Atomics", Value::obj(at), HIDDEN);
    vm.tag(at, "Atomics");
    vm.methods_on(
        at,
        &[
            ("add", 3, |vm, _, args| change(vm, args, |x, y| x.wrapping_add(y))),
            ("and", 3, |vm, _, args| change(vm, args, |x, y| x & y)),
            ("compareExchange", 4, |vm, _, args| {
                let (o, t, i) = place(vm, args, false)?;
                let big = t.kind.is_big();
                let want = if big { vm.to_big(args.get(2))? } else { Value::num(vm.to_int(args.get(2))?) };
                let new = if big { vm.to_big(args.get(3))? } else { Value::num(vm.to_int(args.get(3))?) };
                again(vm, args, i)?;
                let old = vm.typed_get(o, i).unwrap_or(UNDEFINED);
                let s = t.kind.size();
                let mut x = [0u8; 8];
                Vm::store(t.kind, &mut x, want);
                let b = &mut t.bytes().unwrap()[i * s..i * s + s];
                if *b == x[..s] {
                    Vm::store(t.kind, b, new);
                }
                Ok(old)
            }),
            ("exchange", 3, |vm, _, args| change(vm, args, |_, y| y)),
            ("isLockFree", 1, |vm, _, args| {
                let n = vm.to_int(args.get(0))?;
                Ok(Value::bool([1.0, 2.0, 4.0, 8.0].contains(&n)))
            }),
            ("load", 2, |vm, _, args| {
                let (o, _, i) = place(vm, args, false)?;
                Ok(vm.typed_get(o, i).unwrap_or(UNDEFINED))
            }),
            ("notify", 3, |vm, _, args| {
                place(vm, args, true)?;
                if !args.get(2).is_undef() {
                    vm.to_int(args.get(2))?;
                }
                Ok(Value::int(0))
            }),
            ("or", 3, |vm, _, args| change(vm, args, |x, y| x | y)),
            ("pause", 0, |_, _, _| Ok(UNDEFINED)),
            ("store", 3, |vm, _, args| {
                let (o, t, i) = place(vm, args, false)?;
                let v = if t.kind.is_big() { vm.to_big(args.get(2))? } else { Value::num(vm.to_int(args.get(2))? + 0.0) };
                again(vm, args, i)?;
                vm.typed_set(o, i, v)?;
                Ok(v)
            }),
            ("sub", 3, |vm, _, args| change(vm, args, |x, y| x.wrapping_sub(y))),
            ("wait", 4, |vm, _, args| {
                place(vm, args, true)?;
                vm.type_err("Atomics.wait cannot be called in this context")
            }),
            ("xor", 3, |vm, _, args| change(vm, args, |x, y| x ^ y)),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves() {
        for h in [0u16, 1, 0x3ff, 0x400, 0x3c00, 0x7bff, 0x7c00, 0x8001, 0xc000] {
            assert_eq!(f64_to_half(half_to_f64(h)), h);
        }
        assert_eq!(f64_to_half(65519.99), 0x7bff);
        assert_eq!(f64_to_half(2f64.powi(-14) - 1e-12), 0x400);
    }

    #[test]
    fn base64() {
        assert_eq!(base64_out(b"fo?b\xff", false, true), "Zm8/Yv8=");
        assert_eq!(base64_out(b"fo?b\xff", true, false), "Zm8_Yv8");
        assert_eq!(base64_in("Zm8/ Yv8=", false).unwrap(), b"fo?b\xff");
        assert!(base64_in("Zm8/Y", false).is_none());
    }
}
